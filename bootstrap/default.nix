{ pkgs, local }:
let
  inherit (pkgs) lib;
  inherit (import ./metadata.nix)
    identifier
    version
    directory
    launcher
    ;
  interval = 30;
  agentLauncher = pkgs.callPackage ../modules/darwin/agent-launcher/package.nix { };
  progress = pkgs.rustPlatform.buildRustPackage {
    pname = "bootstrap-progress";
    version = "0.1.0";
    src = ./progress;
    cargoLock.lockFile = ./progress/Cargo.lock;
    # Runs before Nix exists. Drop the SDK's unused store libiconv.
    env.RUSTFLAGS = "-C link-arg=-Wl,-dead_strip_dylibs";
  };
  # The setup window (progress/src/bin/setup-window), as an app so that it has
  # a name and an icon in the Dock.
  window = "Setup Your Mac.app";
  windowInfo = pkgs.writeText "Info.plist" (
    lib.generators.toPlist { escape = true; } {
      CFBundleExecutable = "setup-window";
      CFBundleIconFile = "setup";
      CFBundleIdentifier = "org.nix-config.setup-window";
      CFBundleName = lib.removeSuffix ".app" window;
      CFBundlePackageType = "APPL";
      CFBundleShortVersionString = version;
      CFBundleVersion = version;
      NSHighResolutionCapable = true;
    }
  );
  # A single on-demand job spans attempts, including the final Close button.
  # It cannot hold up the main job, its cleanup or its launchd retry timer.
  progressPlist = pkgs.writeText "bootstrap-progress.plist" (
    lib.generators.toPlist { escape = true; } {
      Label = "${identifier}.progress";
      ProgramArguments = [
        "/bin/bash"
        "${directory}/bootstrap.sh"
        "--progress"
        (toString interval)
      ];
      # The window inherits it: a Background one would be drawn at priority 4 on
      # the efficiency cores, like the setup job below.
      ProcessType = "Interactive";
    }
  );
  plist = pkgs.writeText "bootstrap.plist" (
    lib.generators.toPlist { escape = true; } {
      Label = identifier;
      # macOS holds this program responsible for everything setup runs, and the
      # travel profile grants it file access (../modules/darwin/mdm/privacy.nix).
      ProgramArguments = [
        launcher
        "/bin/bash"
        "${directory}/bootstrap.sh"
        "--unattended"
      ];
      RunAtLoad = true;
      StartInterval = interval;
      # Someone is waiting for this. Every child of a Background job runs at
      # priority 4 on the efficiency cores, and at 31 here (ps -o pri).
      ProcessType = "Interactive";
    }
  );
  shell = import ../lib/shell.nix { inherit pkgs; };
  signingReference =
    name:
    let
      item = local.onePassword.${name} or null;
    in
    if item == null then
      ""
    else if builtins.match "op://[^/]+/[^/]+" item != null then
      item
    else
      throw "${name} must be a Connect item reference";
  # assemble SCRIPTS OUTPUT, in an empty directory. The release signs the
  # launcher first, so the same steps build the checked and the signed package.
  assemble = shell.writeShellScript "assemble-travel-bootstrap" ''
    set -euo pipefail
    export PATH=/usr/bin:/bin:/usr/sbin:/sbin
    # An empty root installs no file but leaves a receipt. With --nopayload the
    # finished 1.1.1 install left none (pkgutil --pkg-info, 2026-12-22 UTC).
    # The receipt records this directory as /, and the signer's umask is 077.
    mkdir -m 0755 root
    pkgbuild --root root --scripts "$1" \
      --identifier ${identifier} --version ${version} --install-location / component.pkg
    # InstallEnterpriseApplication needs the product archive's Distribution.
    productbuild --package component.pkg \
      --identifier ${identifier} --version ${version} bootstrap.pkg
    pkgutil --expand-full bootstrap.pkg expanded
    xmllint --xpath \
      '/installer-gui-script/product[@id="${identifier}" and @version="${version}"]' expanded/Distribution
    xmllint --xpath \
      '/installer-gui-script/pkg-ref[@id="${identifier}" and @version="${version}" and .="#component.pkg"]' expanded/Distribution
    diff -r "$1" expanded/component.pkg/Scripts
    xmllint --xpath \
      '/pkg-info[@identifier="${identifier}" and @version="${version}"]' expanded/component.pkg/PackageInfo
    [[ -d expanded/component.pkg/Payload && -z $(ls -A expanded/component.pkg/Payload) ]]
    [[ $(lsbom expanded/component.pkg/Bom) == $'.\t40755\t0/0' ]]
    # The travel Mac reads the repository from its device preferences.
    if grep -r -I -i -E 'githubusercontent|github(\.com)?[:/][A-Za-z0-9_.-]+/' expanded; then
      echo "The package names a repository" >&2
      exit 1
    fi
    mv bootstrap.pkg "$2"
  '';
in
rec {
  travel-warp =
    let
      inherit (import ./metadata.nix) warp;
    in
    pkgs.fetchurl {
      name = "Cloudflare-WARP-${warp.version}.pkg";
      inherit (warp) url;
      sha256 = warp.hash;
    };

  bootstrap-preflight =
    pkgs.runCommand "nix-config-bootstrap-preflight"
      {
        preferLocalBuild = true;
        allowSubstitutes = false;
      }
      ''
        export PATH=/usr/bin:/bin:/usr/sbin:/sbin:$PATH
        export HOME="$TMPDIR"
        mkdir scripts
        install -m 0644 ${plist} scripts/${identifier}.plist
        install -m 0644 ${progressPlist} scripts/${identifier}.progress.plist
        install -m 0755 ${progress}/bin/bootstrap-progress scripts/bootstrap-progress
        install -m 0755 ${lib.getExe agentLauncher} scripts/${baseNameOf launcher}
        app="scripts/${window}/Contents"
        mkdir -p "$app/MacOS" "$app/Resources"
        install -m 0755 ${progress}/bin/setup-window "$app/MacOS/"
        install -m 0644 ${./progress/src/bin/setup-window/setup.icns} "$app/Resources/setup.icns"
        install -m 0644 ${windowInfo} "$app/Info.plist"
        # The linker signed the program alone. Seal the icon and Info.plist too.
        # Nothing may be written into the bundle after this: main's page goes
        # beside it.
        codesign --force --sign - "scripts/${window}"
        codesign --verify --strict --deep "scripts/${window}"
        ${pkgs.llvmPackages.llvm}/bin/llvm-otool -L scripts/bootstrap-progress scripts/${baseNameOf launcher} "$app/MacOS/setup-window" |
          grep -v ':$' > linked
        cat linked
        if grep -F '/nix/store/' linked; then exit 1; fi
        grep -F /WebKit.framework/ linked
        install -m 0644 ${../scripts/bootstrap.sh} scripts/bootstrap.sh
        install -m 0755 ${./postinstall} scripts/postinstall
        # The reader starts exactly this program, and main has its page.
        grep -F "\$package/''${app#scripts/}/MacOS/setup-window" scripts/bootstrap.sh
        page=src/bin/setup-window/page.html
        [[ -s ${./progress}/$page ]]
        grep -F " bootstrap/progress/$page " scripts/bootstrap.sh
        # Preflight with Apple's plist reader. Never call the volume manager
        # or run the daemon, even on a builder with a real console session.
        (
          source scripts/bootstrap.sh
          for account in root _mbsetupuser loginwindow; do
            if (require_console_account "$account"); then exit 1; fi
          done
          require_console_account admin
          apple_silicon 1
          if apple_silicon 0 || apple_silicon ""; then exit 1; fi
          can_bootstrap system installed claim
          ln -s missing dangling
          if can_bootstrap dangling installed claim; then exit 1; fi
          if can_bootstrap system dangling claim; then exit 1; fi
          mkdir -p system/etc/nix-config
          if can_bootstrap system installed claim; then exit 1; fi
          echo travel-mac > installed
          if can_bootstrap absent installed claim; then exit 1; fi
          cp installed system/etc/nix-config/host
          if can_bootstrap system installed claim; then exit 1; fi
          cp installed claim
          if can_bootstrap system installed claim; then
            echo "A stale claim accepted a manual travel installation"
            exit 1
          fi
          cp installed system/etc/nix-config/unattended
          cp installed unattended
          can_bootstrap system installed claim
          if can_bootstrap system missing claim; then exit 1; fi
          echo example-mac > system/etc/nix-config/host
          if can_bootstrap system installed claim; then exit 1; fi
          echo "PASS: skip existing and legacy hosts, resume only the claimed first switch"
          # What the refused first install left on the travel Mac, 2026-12-22 UTC.
          mkdir -p mini/etc mini/nix mini/Library/LaunchDaemons
          echo nix > mini/etc/synthetic.conf
          nix_unfinished mini
          ln -s /nix/unmounted mini/Library/LaunchDaemons/org.nixos.nix-daemon.plist
          if nix_unfinished mini; then exit 1; fi
          echo "PASS: rerun the Nix installer after an interrupted install, never over a finished one"
          echo '{"Containers":[{"Volumes":[{"Name":"Data","Roles":["Data"]}]}]}' > volumes
          allow_new_data volumes
          plutil -insert Containers.0.Volumes.1 -json '{"Name":"Data","Roles":[]}' volumes
          if (allow_new_data volumes); then exit 1; fi
          state=$PWD work=$PWD
          echo '{"VolumeName":"Data","MountPoint":"/Volumes/Data","FilesystemType":"apfs","APFSContainerReference":"boot","VolumeUUID":"00000000-0000-0000-0000-000000000000"}' > info
          verify_data info boot
          if (verify_data info other); then exit 1; fi
          plutil -replace VolumeUUID -string '11111111-1111-1111-1111-111111111111' info
          if (verify_data info boot); then exit 1; fi
          echo '{"vault":{"id":"vault"},"id":"item","fields":[{"label":"unrelated","value":"wrong"},{"label":"access-token","value":"fixture"}]}' > response
          [[ $(access_token response vault item) == fixture ]]
          if (access_token response other item); then exit 1; fi
          if (access_token response vault other); then exit 1; fi
          echo '{"Host":"travel-mac","DataVolume":"internal"}' > managed
          [[ $(managed_host managed) == travel-mac && $(managed_data_volume managed) == internal ]]
          plutil -replace Host -string 'mac" or 1' managed
          if (managed_host managed); then exit 1; fi
          plutil -replace DataVolume -string shared managed
          if (managed_data_volume managed); then exit 1; fi
          plutil -replace Host -string example-mac managed
          if (managed_host managed); then exit 1; fi
          plutil -replace DataVolume -string external managed
          if (managed_data_volume managed); then exit 1; fi
          (
            umask 077
            state=$PWD/private work=$PWD/private/run
            mkdir -p "$work"
            if (read_settings missing); then exit 1; fi
            if (read_settings managed); then exit 1; fi
            [[ ! -e $state/settings ]]
            echo '{"Host":"travel-mac","DataVolume":"internal","Repository":"https://example.invalid/setup.git","ConnectHost":"http://10.0.0.1:8091","ConnectFallbackHost":"https://fallback.example.invalid","VaultID":"aaaaaaaaaaaaaaaaaaaaaaaaaa","ItemID":"bbbbbbbbbbbbbbbbbbbbbbbbbb","TravelToken":"fixture","ConnectFallbackClientId":"fixture","ConnectFallbackClientSecret":"fixture"}' > device
            # Deliver settings only once the installed script reports waiting.
            # The same attempt must continue, regardless of delivery order.
            if settings_ready device privacy; then exit 1; fi
            echo '{"LauncherRequirement":"fixture","ExpectedLogin":"expected"}' > privacy
            (
              state=$PWD/mismatch
              mkdir "$state"
              check_login expected privacy
              setup_owned "$state"
              check_login other privacy
              [[ $(<"$state/wrong-login") == "This Mac's login is named \"other\", but the setup expects \"expected\". Erase the Mac and create the login with the expected name." ]]
              [[ $(stat -f %Lp "$state/wrong-login") == 600 ]]
              if setup_owned "$state"; then exit 1; fi
              # Acknowledging the correction clears the names but still blocks setup.
              : > "$state/wrong-login"
              if setup_owned "$state"; then exit 1; fi
            )
            echo "PASS: mismatched logins receive the local correction and stop retries"
            settings_ready device privacy
            mv device incoming
            uid=$EUID
            mkdir -p "$work/dev" "$work/etc/nix-config"
            touch "$work/dev/console"
            wait_for_settings device privacy "$work" | (
              read -r phase
              [[ $phase == '@setup waiting' && ! -e device && ! -e $state/settings ]]
              mv incoming device
              read -r phase
              [[ $phase == '@setup preparing' ]]
            )
            # A manual switch during the wait must win even if settings
            # become available on the same tick.
            (if wait_for_settings device delayed-privacy "$work"; then exit 1; fi) | (
              read -r phase
              [[ $phase == '@setup waiting' ]]
              echo travel-mac > "$work/etc/nix-config/host"
              cp privacy delayed-privacy
            )
            echo "PASS: manual recovery stops the settings wait"
            read_settings device
            [[ $(stat -f %Lp "$state/settings") == 600 ]]
            cmp device "$state/settings"
            plutil -replace TravelToken -string renewed device
            read_settings device
            grep -q 'Bearer renewed' "$work/header" || { echo "Stale credentials after profile correction"; exit 1; }
            read_settings missing
            [[ $host == travel-mac && $data_volume == internal ]]
            echo "PASS: settings delivered after the installer starts resume the same attempt"
          )
          echo "PASS: wait for the device profile, retain only validated private settings across retries"
          echo "PASS: verify boot container, volume identity, item, vault and field"
          echo '{"MountPoint":"/Volumes/Data","Internal":false}' > external
          verify_external external
          plutil -replace MountPoint -string /System/Volumes/Data external
          if (verify_external external); then exit 1; fi
          plutil -replace MountPoint -string /Volumes/Data external
          plutil -replace Internal -bool true external
          if (verify_external external); then exit 1; fi
          echo "PASS: an external Data rule refuses a stale folder and a boot-disk volume"
          echo "PASS: accept only a safe managed Host and a known DataVolume rule"
          echo "PASS: wait for login and never duplicate an unmounted Data volume"
        )
        mv scripts "$out"
      '';

  travel-bootstrap =
    pkgs.runCommand "nix-config-bootstrap-${version}.pkg"
      {
        preferLocalBuild = true;
        allowSubstitutes = false;
      }
      ''
        export HOME="$TMPDIR"
        ${assemble} ${bootstrap-preflight} "$out"
      '';

  sign-travel-bootstrap = shell.writeShellApplication {
    name = "sign-travel-bootstrap";
    runtimeInputs = [
      pkgs.rcodesign
      pkgs.openssl
      pkgs.coreutils
    ];
    text = ''
      umask 077
      [[ $# == 1 && ( $1 == --self-test || $1 == *.pkg ) ]] || {
        echo "usage: sign-travel-bootstrap OUTPUT.pkg | --self-test" >&2
        exit 2
      }
      tmp=$(mktemp -d)
      trap 'rm -rf -- "$tmp"' EXIT
      # read_identity REFERENCE OUTPUT
      read_identity() {
        local field
        [[ $1 == op://*/* ]] || {
          echo "Set onePassword.installerSigningReference and travelLauncherReference, and run with NIX_CONFIG_LOCAL and --impure" >&2
          exit 1
        }
        # The key was generated and stored first; the public certificate is
        # added beside it once issued. Both reach disk only in the private
        # temporary directory, removed on exit.
        for field in certificate private_key; do
          ${pkgs.python3}/bin/python3 -I ${../scripts}/onepassword-connect-read.py \
            "$HOME/.config/op/connect.env" "$1/$field" > "$tmp/$field.pem"
        done
        # Separate commands, so errexit stops on a field that does not parse;
        # process substitution would hide that failure and compare nothing.
        openssl x509 -in "$tmp/certificate.pem" -noout -pubkey > "$tmp/certificate.pub"
        openssl pkey -in "$tmp/private_key.pem" -pubout > "$tmp/private_key.pub"
        if ! cmp -s "$tmp/certificate.pub" "$tmp/private_key.pub"; then
          echo "The stored certificate does not match the stored private key" >&2
          exit 1
        fi
        { cat "$tmp/certificate.pem"; echo; cat "$tmp/private_key.pem"; } > "$2"
      }
      pem="$tmp/identity.pem"
      timestamp=()
      mkdir "$tmp/launcher" "$tmp/package"
      if [[ $1 == --self-test ]]; then
        openssl req -new -x509 -newkey rsa:2048 -noenc -quiet -days 1 \
          -subj '/CN=Disposable installer test' -keyout "$pem" -out "$pem"
        # install-agent generates a disposable launcher identity here.
        timestamp=(--timestamp-url none)
        output="$tmp/signed.pkg"
      else
        output=$1
        [[ ! -e $output && ! -L $output ]] || { echo "Output exists" >&2; exit 1; }
        read_identity ${lib.escapeShellArg (signingReference "installerSigningReference")} "$pem"
        # The certificate the travel profile's file access names.
        read_identity ${lib.escapeShellArg (signingReference "travelLauncherReference")} "$tmp/launcher/identity.pem"
      fi
      cp -R --preserve=mode ${bootstrap-preflight} "$tmp/scripts"
      chmod -R u+w "$tmp/scripts"
      (
        cd "$tmp/launcher"
        ${agentLauncher}/bin/install-agent sign ${lib.getExe agentLauncher} ${agentLauncher.identifier} signed
        install -m 0755 signed "$tmp/scripts/${baseNameOf launcher}"
      )
      (
        cd "$tmp/package"
        ${assemble} "$tmp/scripts" "$tmp/unsigned.pkg"
      )
      rcodesign sign -C /dev/null "''${timestamp[@]}" --pem-file "$pem" \
        "$tmp/unsigned.pkg" "$output"
      /usr/sbin/pkgutil --expand-full "$output" "$tmp/signed"
      /usr/bin/codesign --verify --strict --deep --verbose=2 "$tmp/signed/component.pkg/Scripts/${window}"
      /usr/bin/shasum -a 256 "$output"
      /usr/bin/codesign -d -r- "$tmp/scripts/${baseNameOf launcher}"
      if [[ $1 == --self-test ]]; then
        /usr/sbin/pkgutil --check-signature "$output" > "$tmp/status" || [[ $? == 1 ]]
        cat "$tmp/status"
        grep -q 'Disposable installer test' "$tmp/status"
        grep -qi 'signed by .*untrusted\|signed by .*not trusted' "$tmp/status"
      else
        /usr/sbin/pkgutil --check-signature "$output" > "$tmp/status"
        grep -Eq '^[[:space:]]*1\. Developer ID Installer:' "$tmp/status" || {
          echo "Expected a Developer ID Installer leaf certificate" >&2
          exit 1
        }
        echo "Developer ID Installer signature verified"
      fi
    '';
  };
}
