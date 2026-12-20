{ pkgs, local }:
let
  inherit (pkgs) lib;
  inherit (import ./metadata.nix) identifier version;
  directory = "/Library/Management/nix-config";
  daemon = "/Library/LaunchDaemons/${identifier}.plist";
  plist = pkgs.writeText "bootstrap.plist" (
    lib.generators.toPlist { escape = true; } {
      Label = identifier;
      ProgramArguments = [
        "/bin/bash"
        "${directory}/bootstrap.sh"
        "--unattended"
      ];
      RunAtLoad = true;
      StartInterval = 120;
      ProcessType = "Background";
    }
  );
  shell = import ../lib/shell.nix { inherit pkgs; };
  item = local.onePassword.installerSigningReference or null;
in
rec {
  travel-bootstrap =
    pkgs.runCommand "nix-config-bootstrap-${version}.pkg"
      {
        preferLocalBuild = true;
        allowSubstitutes = false;
      }
      ''
        export PATH=/usr/bin:/bin:/usr/sbin:/sbin:$PATH
        export HOME="$TMPDIR"
        mkdir -p payload${directory} payload/Library/LaunchDaemons scripts
        install -m 0644 ${plist} payload${daemon}
        install -m 0644 ${../scripts/bootstrap.sh} payload${directory}/bootstrap.sh
        install -m 0755 ${./postinstall} scripts/postinstall
        # Preflight with Apple's plist reader. Never call the volume manager
        # or run the daemon, even on a builder with a real console session.
        (
          source payload${directory}/bootstrap.sh
          for account in root _mbsetupuser loginwindow; do
            if (require_console_account "$account"); then exit 1; fi
          done
          require_console_account admin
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
        /usr/bin/pkgbuild --root payload --scripts scripts --ownership recommended \
          --identifier ${identifier} --version ${version} --install-location / bootstrap.pkg
        /usr/sbin/pkgutil --expand-full bootstrap.pkg expanded
        cmp scripts/postinstall expanded/Scripts/postinstall
        grep -F 'identifier="${identifier}"' expanded/PackageInfo
        grep -F 'version="${version}"' expanded/PackageInfo
        /usr/sbin/pkgutil --payload-files bootstrap.pkg > files
        if grep -E '\.py$' files; then exit 1; fi
        # The signature names the signing organization, so the package must
        # name no repository; the mini reads it from managed settings.
        if grep -r -I -i -E 'githubusercontent|github(\.com)?[:/][A-Za-z0-9_.-]+/' expanded; then
          echo "The package names a repository" >&2
          exit 1
        fi
        for path in ${daemon} ${directory}/bootstrap.sh; do
          grep -Fx ".$path" files
          cmp "payload$path" "expanded/Payload$path"
        done
        mv bootstrap.pkg "$out"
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
      pem="$tmp/identity.pem"
      timestamp=()
      if [[ $1 == --self-test ]]; then
        openssl req -new -x509 -newkey rsa:2048 -noenc -quiet -days 1 \
          -subj '/CN=Disposable installer test' -keyout "$pem" -out "$pem"
        timestamp=(--timestamp-url none)
        output="$tmp/signed.pkg"
      else
        output=$1
        [[ ! -e $output && ! -L $output ]] || { echo "Output exists" >&2; exit 1; }
        reference=${
          lib.escapeShellArg (
            if item == null then
              ""
            else if builtins.match "op://[^/]+/[^/]+" item != null then
              item
            else
              throw "installerSigningReference must be a Connect item reference"
          )
        }
        [[ $reference == op://*/* ]] || {
          echo "Set onePassword.installerSigningReference and run with NIX_CONFIG_LOCAL and --impure" >&2
          exit 1
        }
        # The key was generated and stored first; the public certificate is
        # added beside it once issued. Both reach disk only in the private
        # temporary directory, removed on exit.
        for field in certificate private_key; do
          ${pkgs.python3}/bin/python3 -I ${../scripts}/onepassword-connect-read.py \
            "$HOME/.config/op/connect.env" "$reference/$field" > "$tmp/$field.pem"
        done
        # Separate commands, so errexit stops on a field that does not parse;
        # process substitution would hide that failure and compare nothing.
        openssl x509 -in "$tmp/certificate.pem" -noout -pubkey > "$tmp/certificate.pub"
        openssl pkey -in "$tmp/private_key.pem" -pubout > "$tmp/private_key.pub"
        if ! cmp -s "$tmp/certificate.pub" "$tmp/private_key.pub"; then
          echo "The stored certificate does not match the stored private key" >&2
          exit 1
        fi
        cat "$tmp/certificate.pem" "$tmp/private_key.pem" > "$pem"
      fi
      rcodesign sign -C /dev/null "''${timestamp[@]}" --pem-file "$pem" \
        ${travel-bootstrap} "$output"
      /usr/bin/shasum -a 256 "$output"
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
