{
  host,
  lib,
  local,
  pkgs,
  unattended,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  launchd = import ../../lib/launchd.nix;
  # Xcode's Mac App Store id. `mas lookup 497799835` answered "Xcode 27.1,
  # By: Apple Inc." on 2026-10-17.
  inherit (import ../../bootstrap/metadata.nix) xcodeId;
  travel = host == "travel-mac";
  xcode = "/Applications/Xcode.app";
  developer = "${xcode}/Contents/Developer";
  # Only the two optional components can wait: a failed download must not stop
  # the rest of the setup, and the job below tries again.
  deferDownload = lib.optionalString travel " || echo >&2 'warning: optional Xcode component pending, trying again at the next login or rebuild'";

  # mas must run inside the signed-in user's GUI session: the App Store
  # download daemons answer that session, not root's (mas-cli/mas#1221, where
  # every masApps install failed under activation but worked from a terminal).
  # Same construction as dock.nix.
  asUser = ''launchctl asuser "$(id -u -- ${lib.escapeShellArg local.user})" sudo -n --set-home --user=${lib.escapeShellArg local.user} --'';

  xcodeBuild = "/usr/bin/plutil -extract ProductBuildVersion raw ${xcode}/Contents/version.plist";
  # The last Xcode build this Mac finished setting up.
  finishedBuild = "/private/var/db/nix-config-xcode-build";
  # A rebuild and the job below never set Xcode up at the same time.
  locked = "/usr/bin/lockf -k /private/var/run/nix-config-xcode.lock";

  # Everything an installed Xcode still needs.
  setUpXcode = shell.writeShellScript "set-up-xcode" ''
    set -eo pipefail
    PATH=/usr/bin:/bin:/usr/sbin:/sbin
    xcode_build=$(${xcodeBuild})
    # Prepare Xcode before every other program gets its tools from it, because
    # git, clang and Homebrew stop while its license is not accepted. Until
    # then this variable alone chooses Xcode, and only for this script.
    export DEVELOPER_DIR=${developer}
    # Xcode refuses xcodebuild and the toolchain until its license is
    # accepted, and an App Store update can ask again.
    if ! /usr/bin/xcodebuild -license check >/dev/null 2>&1; then
      echo >&2 "accepting the Xcode license..."
      /usr/bin/xcodebuild -license accept
    fi
    # The system packages (MobileDevice and friends) Xcode otherwise installs
    # behind an admin prompt on first launch.
    if ! /usr/bin/xcodebuild -checkFirstLaunchStatus >/dev/null 2>&1; then
      echo >&2 "running Xcode first-launch tasks..."
      /usr/bin/xcodebuild -runFirstLaunch
    fi
    # xcode-select prints the variable when it is set, not what is selected.
    unset DEVELOPER_DIR
    if [ "$(/usr/bin/xcode-select --print-path 2>/dev/null)" != ${developer} ]; then
      echo >&2 "selecting ${xcode}..."
      /usr/bin/xcode-select --switch ${developer}
    fi
    # App Store updates can leave only older runtimes installed. Match the
    # Simulator SDK and check availability in the user's CoreSimulator session.
    ios_runtime_available() {
      ${asUser} /usr/bin/xcrun simctl list runtimes -j | \
        ${lib.getExe pkgs.jq} -r --arg sdk "$ios_sdk" '
          any(.runtimes[]; .platform == "iOS" and .version == $sdk and .isAvailable == true)
        '
    }
    ensure_ios_runtime() {
      ios_sdk=$(${asUser} /usr/bin/xcrun --sdk iphonesimulator --show-sdk-version) || return 1
      [ -n "$ios_sdk" ] || { echo >&2 "missing iOS Simulator SDK version"; return 1; }
      ios_available=$(ios_runtime_available) || return 1
      if [ "$ios_available" = false ]; then
        echo >&2 "downloading the iOS $ios_sdk Simulator runtime..."
        # Without the variant, Xcode 26.3 answered "iOS 26.2 is not available
        # for download"; with it, the same download worked (travel Mac,
        # 2026-12-22). Every Mac here is Apple silicon.
        ${asUser} /usr/bin/xcodebuild -downloadPlatform iOS -buildVersion "$ios_sdk" \
          -architectureVariant arm64 || return 1
        ios_available=$(ios_runtime_available) || return 1
      fi
      if [ "$ios_available" != true ]; then
        echo >&2 "iOS $ios_sdk Simulator runtime is unavailable"
        return 1
      fi
    }
    # Older runtimes stay installed after an Xcode update, and test runs keep
    # picking them. On iOS 27.0 the home screen aborts seconds after a cold
    # boot (-[RBSAssertion dealloc] in its wallpaper snapshot), and macOS
    # shows each abort as "SpringBoard quit unexpectedly". `xcodebuild
    # -downloadPlatform iOS -buildVersion <version> -architectureVariant arm64`
    # restores one.
    # simctl shuts down booted devices before it deletes their runtime, so a
    # runtime in use waits for the next rebuild.
    remove_old_ios_runtimes() {
      ios_devices=$(${asUser} /usr/bin/xcrun simctl list devices booted -j) || return 1
      ios_runtimes=$(${asUser} /usr/bin/xcrun simctl runtime list -j) || return 1
      old_runtimes=$(printf '%s' "$ios_runtimes" | \
        ${lib.getExe pkgs.jq} -r --arg sdk "$ios_sdk" --argjson devices "$ios_devices" '
          def parts: split(".") | map(tonumber);
          .[]
          | select(.platformIdentifier == "com.apple.platform.iphonesimulator" and .deletable)
          | select((.version | parts) < ($sdk | parts))
          | [ .identifier, .version,
              (if ($devices.devices[.runtimeIdentifier] // []) == [] then "unused" else "booted" end) ]
          | @tsv
        ') || return 1
      [ -n "$old_runtimes" ] || return 0
      printf '%s\n' "$old_runtimes" | while IFS="$(printf '\t')" read -r id version use; do
        if [ "$use" = booted ]; then
          echo >&2 "keeping the iOS $version Simulator runtime: a simulator is running on it"
        else
          echo >&2 "removing the outdated iOS $version Simulator runtime..."
          ${asUser} /usr/bin/xcrun simctl runtime delete "$id" </dev/null || return 1
        fi
      done
    }
    # A simulated device can't start without its runtime, and each keeps
    # gigabytes: 15 devices for iOS 27.0 and 27.1 held 37 GB on the Studio with
    # 18 GB free (2026-12-22), and the owner had them deleted. A device goes
    # only when its iOS is older than the SDK's and no longer installed, so one
    # that is briefly unavailable after an Xcode update stays.
    remove_old_ios_devices() {
      ios_devices=$(${asUser} /usr/bin/xcrun simctl list devices -j) || return 1
      ios_runtimes=$(${asUser} /usr/bin/xcrun simctl runtime list -j) || return 1
      old_devices=$(printf '%s' "$ios_devices" | \
        ${lib.getExe pkgs.jq} -r --arg sdk "$ios_sdk" --argjson runtimes "$ios_runtimes" '
          def parts($separator): split($separator) | map(tonumber);
          "com.apple.CoreSimulator.SimRuntime.iOS-" as $prefix
          | [ $runtimes[].runtimeIdentifier ] as $installed
          | .devices | to_entries[]
          | .key as $runtime
          | select($runtime | startswith($prefix))
          | select(($runtime | ltrimstr($prefix) | parts("-")) < ($sdk | parts(".")))
          | select($installed | index($runtime) == null)
          | .value[] | select(.isAvailable == false)
          | [ .udid, .name ] | @tsv
        ') || return 1
      [ -n "$old_devices" ] || return 0
      printf '%s\n' "$old_devices" | while IFS="$(printf '\t')" read -r id name; do
        echo >&2 "removing the simulator $name: its iOS version is gone..."
        ${asUser} /usr/bin/xcrun simctl delete "$id" </dev/null || return 1
      done
    }
    ios_available=false
    ensure_ios_runtime${deferDownload}
    if [ "$ios_available" = true ]; then
      remove_old_ios_runtimes \
        || echo >&2 "warning: outdated iOS Simulator runtimes were not removed, retry on the next rebuild"
      remove_old_ios_devices \
        || echo >&2 "warning: simulators without a runtime were not removed, retry on the next rebuild"
    fi

    # Xcode 27 ships without the Metal shader compiler, so any project with a
    # .metal file fails with "cannot execute tool 'metal' due to missing
    # Metal Toolchain" until this component is downloaded.
    if ! /usr/bin/xcodebuild -showComponent metalToolchain 2>/dev/null | grep -q 'Status: installed'; then
      echo >&2 "downloading the Metal Toolchain..."
      /usr/bin/xcodebuild -downloadComponent MetalToolchain${deferDownload}
    fi
    ${lib.optionalString travel ''
      if [ "$ios_available" = true ] &&
        /usr/bin/xcodebuild -license check >/dev/null 2>&1 &&
        /usr/bin/xcodebuild -checkFirstLaunchStatus >/dev/null 2>&1 &&
        /usr/bin/xcodebuild -showComponent metalToolchain 2>/dev/null | grep -q 'Status: installed'; then
        printf '%s\n' "$xcode_build" > ${finishedBuild}
      fi
    ''}
  '';

  finishXcode = shell.writeShellScript "finish-xcode" ''
    set -eo pipefail
    [ -x ${developer}/usr/bin/xcodebuild ] || exit 0
    [ "$(${xcodeBuild})" != "$(/bin/cat ${finishedBuild} 2>/dev/null)" ] || exit 0
    exec ${locked} ${setUpXcode}
  '';
in
{
  # Xcode, for iOS development, from the Mac App Store.
  #
  # Why this module and not `homebrew.masApps`:
  #
  # - masApps goes through `brew bundle`, which installs Homebrew's `mas`
  #   formula when it is missing. Formulae are reserved for nixpkgs gaps
  #   (homebrew.nix), and nixpkgs has mas.
  # - With `onActivation.upgrade = true`, brew bundle also upgrades outdated
  #   App Store apps. A pending Xcode update would then download about 3 GB in
  #   the middle of a rebuild, and a failed mas upgrade makes brew bundle exit
  #   non-zero, which aborts the switch half-applied (see the SUDO_ASKPASS note
  #   in homebrew.nix). mas-cli/mas#1221 reports exactly that failure while an
  #   App Store update is pending.
  #
  # Nor nix-darwin's own `programs.mas` (modules/programs/mas.nix, read at
  # 3b80bdb, 26.11): it runs mas through plain sudo, outside the GUI session
  # mas needs (see asUser); its "not signed in" branch is `exit 0`, which ends
  # the whole activation; and it updates every App Store app by default.
  #
  # Install once, then leave updates to the App Store, like Chrome and ChatGPT
  # in homebrew.nix: there is no `mas update` here, so a rebuild never upgrades
  # Xcode. The App Store does not let a version be pinned, and App Store
  # submissions require a recent SDK anyway.
  #
  # mas installs as root: since Apple's CVE-2025-43411 fix it hands the
  # package to /usr/sbin/installer, re-executing itself through
  # `sudo MAS_NO_AUTO_INDEX=1 mas ...`
  # (Sources/mas/Utilities/Processes/Sudo.swift at v7.0.0). The
  # NOPASSWD:SETENV entry in sudo.nix lets that run unattended.
  environment.systemPackages = lib.optional (!travel) pkgs.mas;

  # The asc CLI (./homebrew.nix) sends command telemetry by default and, once a
  # day, runs `npx skills check` in the background. Skills here are vendored
  # and pinned in each project, so that check only reports noise.
  environment.variables = {
    ASC_TELEMETRY_DISABLED = "1";
    ASC_SKILLS_AUTO_CHECK = "0";
  };

  # postActivation runs after Homebrew in the pinned activation-scripts.nix.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    ${
      if travel then
        ''
          # Apple Business delivers Xcode once the organization holds a license,
          # possibly after enrollment. Until then the Command Line Tools stay
          # selected, and the job below sets Xcode up once it is there.
          if [ ! -x ${developer}/usr/bin/xcodebuild ]; then
            echo >&2 "warning: Apple Business has not delivered Xcode yet; using the Command Line Tools."
          fi
        ''
      else
        ''
          if [ ! -d ${xcode} ]; then
            echo >&2 "installing Xcode from the Mac App Store (about 3 GB)..."
            # A missing App Store sign-in is something only the account owner can
            # fix, so it warns rather than failing every unrelated rebuild.
            ${asUser} ${lib.getExe pkgs.mas} install ${xcodeId} \
              || echo >&2 "warning: Xcode was not installed; sign in to the App Store and rebuild"
          fi
        ''
    }

    ${lib.optionalString (!unattended) ''
      if [ -x ${developer}/usr/bin/xcodebuild ]; then
        ${locked} ${setUpXcode}
      fi
    ''}
  '';

  # Apple decides when it sends Xcode: before, during or after setup. macOS also
  # updates it by itself. Each time Xcode needs its license, simulator and Metal
  # Toolchain, which are gigabytes more. This job gets them on its own, so the
  # first setup goes on beside it and never waits. It runs once the first switch
  # loads it, when an app is added to /Applications, replaced or removed there,
  # and when a try of the setup starts or ends. Each login starts it too
  # (../home/login-apps.nix), for a run that failed or that a restart cut off.
  # For an Xcode that is already set up it only compares two version numbers.
  launchd.daemons.xcode-setup = lib.mkIf travel {
    serviceConfig = {
      ProgramArguments = launchd.waitForStore [ "${finishXcode}" ];
      RunAtLoad = true;
      WatchPaths = [
        "/Applications"
        "${xcode}/Contents/version.plist"
        "/private/var/db/nix-config-bootstrap"
      ];
      StandardOutPath = "/var/log/nix-config-xcode.log";
      StandardErrorPath = "/var/log/nix-config-xcode.log";
    };
  };
}
