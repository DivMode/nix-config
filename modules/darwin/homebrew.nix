{
  config,
  host,
  inputs,
  lib,
  local,
  pkgs,
  sudoAskpass,
  unattended,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  apps = import ./mdm/apps.nix { inherit lib; };
  declared = map (cask: cask.name) config.homebrew.casks;
  installed = lib.filter (app: app != null) (map (name: apps.casks.${name} or null) declared);

  # Homebrew marks every app it installs as downloaded, and macOS asks before
  # the first open of a marked app. During the travel Mac's setup that stopped
  # LinearMouse (syspolicyd: type=QuarantineFirstOpen). Homebrew 7.0.15 has no
  # opt-out (Library/Homebrew/cask/quarantine.rb; 5.0.0 deprecated
  # --no-quarantine) and no profile key covers it, so remove the mark here, only
  # from an app whose whole bundle still verifies against ./mdm/apps.nix.
  #
  # Not plain --strict: that also refuses Finder marks, which are not part of
  # the signed code and which Chrome's files can carry ("Disallowed xattr
  # com.apple.FinderInfo", travel Mac, 2026-12-22).
  openWithoutWarning = shell.writeShellApplication {
    name = "open-apps-without-warning";
    text = ''
      while [ $# -gt 0 ]; do
        app=$1 requirement=$2
        shift 2
        /usr/bin/xattr -p com.apple.quarantine "$app" >/dev/null 2>&1 || continue
        if /usr/bin/codesign --verify --deep --strict=symlinks --test-requirement="=$requirement" "$app"; then
          echo >&2 "removing the download warning from $app..."
          /usr/bin/find "$app" ! -type l -xattrname com.apple.quarantine \
            -exec /usr/bin/xattr -d com.apple.quarantine {} + \
            || echo >&2 "warning: $app may still ask before it first opens"
        else
          echo >&2 "warning: $app does not match its entry in mdm/apps.nix, so macOS will ask before it first opens"
        fi
      done
    '';
  };
in
{
  # A new cask without its identities would ask the owner for every permission.
  assertions = map (name: {
    assertion = apps.casks ? ${name};
    message = "The cask \"${name}\" has no entry in modules/darwin/mdm/apps.nix. Add its app's signed identities there, or null if it installs no app.";
  }) declared;

  # Before Home Manager's fragment, which opens some of these apps.
  system.activationScripts.postActivation.text = lib.mkBefore ''
    ${lib.getExe openWithoutWarning} ${
      lib.escapeShellArgs (
        lib.concatMap (app: [
          app.path
          (lib.head app.clients).CodeRequirement
        ]) installed
      )
    }
  '';

  # Vendor CLIs must also be visible to noninteractive deploy shells. The
  # default brew shellenv integration runs only from /etc/zshrc; the installed
  # CLI was absent from an editor-launched login shell's PATH on 2026-09-20.
  # Append so Nix-owned tools retain priority, including in existing app trees
  # that already inherited nix-darwin's environment-initialized marker.
  programs.zsh.shellInit = ''
    case ":$PATH:" in
      *":${config.homebrew.prefix}/bin:"*) ;;
      *) export PATH="$PATH:${config.homebrew.prefix}/bin" ;;
    esac
  '';

  nix-homebrew = {
    enable = true;
    user = local.user;
    # No Intel prefix. Nothing declared here is an x86_64-only formula or cask:
    # on 2026-10-06 /usr/local/bin/brew listed 0 packages, and every rebuild
    # warned that the prefix was set up while Rosetta was not installed.
    enableRosetta = false;
    autoMigrate = true;
    mutableTaps = false;
    taps = {
      "homebrew/homebrew-core" = inputs.homebrew-core;
      "homebrew/homebrew-cask" = inputs.homebrew-cask;
      "divmode/homebrew-tap" = inputs.homebrew-divmode-tap;
    };
  };

  # nix-darwin's Homebrew activation only warns when brew is absent. Keep
  # nix-homebrew's prefix setup and the generated bundle command, with a
  # non-interactive (extraEnv below), fatal first install. The command's sudo
  # drops from root to the user, which never asks for a password.
  system.activationScripts.homebrew.text = lib.mkIf unattended (
    lib.mkForce ''
      /bin/date >&2 '+@setup at %s%n@setup apps%nStarted at %H:%M:%S'
      ${config.system.activationScripts.setup-homebrew.text}
      echo >&2 "Homebrew bundle (unattended)..."
      downloads=${lib.escapeShellArg "${local.homeDirectory}/Library/Caches/Homebrew/downloads"}
      unset SUDO_ASKPASS
      # Homebrew shows how far a download is only in a terminal. On a slow
      # connection the setup window stood still for minutes, so say it here.
      (
        said=
        while sleep 5 && kill -0 $$; do
          read -r size _ < <(/usr/bin/du -sm "$downloads") || continue
          [[ $size == "$said" ]] || echo "Downloaded $size MB of apps so far"
          said=$size
        done
      ) >&2 2>/dev/null &
      reporter=$!
      disown
      ${config.homebrew.onActivation.brewBundleCmd { onlyCheck = false; }} || exit 1
      kill "$reporter"
      # The rest of the activation: ./xcode.nix has a job of its own.
      /bin/date >&2 '+@setup at %s%n@setup settings%nStarted at %H:%M:%S'
    ''
  );

  homebrew = {
    enable = true;
    taps = builtins.attrNames config.nix-homebrew.taps;

    # Portable command-line tools belong to Nix/Home Manager. Add a formula
    # here only when nixpkgs is concretely unavailable or broken, and document
    # that exception beside the declaration.
    brews = [
      # App Store Connect CLI (signing, TestFlight, submissions). nixpkgs has
      # it as `asccli`, but the pinned nixpkgs carries 1.5.4 while upstream is
      # on 5.x, which is the version its agent skills are written against.
      # Its environment settings are in ./xcode.nix.
      "asc"
    ];
    casks = [
      "google-chrome"

      # ChatGPT.app, which carries the codex CLI. A plain auto_updates cask
      # like google-chrome: Homebrew installs it once and the app's bundled
      # Sparkle keeps it current from OpenAI's own appcast (the cask's url is
      # OpenAI's versioned zip, so Homebrew is not a repackager here). No
      # `greedy`, deliberately: bundle's greedy path is
      # `Cask#outdated?(greedy: true)`, which treats ANY installed/declared
      # mismatch as outdated (Library/Homebrew/cask/cask.rb, outdated_version),
      # and the lock's definition is normally days behind what Sparkle has
      # already installed.
      #
      # History, so nobody re-adds the pin: from 2026-09-01 (PR #38) to
      # 2026-09-05 this was served from the in-repo pinned tap with a Sparkle
      # kill switch in user defaults (SUEnableAutomaticChecks and
      # SUAutomaticallyUpdate = false in com.openai.codex), to hold 26.825
      # back after 26.831 broke in use. Measured 2026-09-05 on 26.901.41600:
      # activation wrote both keys false at 21:42:06 local; the app was
      # relaunched at 21:42:40; by 21:42:50 both read true again. The app is
      # Electron with Sparkle behind its autoUpdater API and re-asserts the
      # flags on every launch, and the bundle carries no app-level preference
      # that drives them. A pin that cannot survive a launch holds nothing, so
      # the tap entry, the vendored cask, the kill-switch module and the
      # update.sh refresh for it were all removed together. If a release ever
      # has to be held back again, the mechanism has to be one the app cannot
      # overwrite — a managed-preferences profile — not user defaults.
      "chatgpt"

      "raycast"

      # T3 Code, the agent control plane (./t3code.nix holds its machine
      # policy: telemetry off, providers pinned to this Mac's launchers). The
      # lock's definition must be v0.1.12 or later; earlier releases sent
      # hashes of the Claude and Codex account IDs.
      #
      # Updated by hand with the app's own Update button: its updater checks
      # every 4 hours and installs only when the user asks (ManagedUpdatesMode
      # in pingdotgg/t3code packages/contracts/src/managedPolicy.ts). Never
      # `greedy`: the app runs releases ahead of this pin, and greedy treats
      # any version mismatch as outdated, so activation would downgrade it.
      "t3-code"

      # BareDeck, the Stream Deck app (DivMode/baredeck; ../home/baredeck.nix
      # links its deck file). Installed the way its users install it, from the
      # DivMode tap's cask: BareDeck.app in /Applications, where Finder,
      # Spotlight and Raycast list it, and the app's own first start, token and
      # login item. A cask upgrade quits the running BareDeck and opens the new
      # one. It is not notarized, but activation removes the download mark that
      # would make macOS ask for "Open Anyway" (openWithoutWarning above).
      "divmode/tap/baredeck"

      # Elgato's Stream Deck app is deliberately NOT declared. BareDeck
      # (`divmode/tap/baredeck` above) drives the Stream Deck MK.2 instead (#323),
      # and only one program can own the device. Elgato's app is still the only
      # way to update the MK.2's firmware. When that is needed, add
      # "elgato-stream-deck" here (an auto_updates cask whose .pkg installs
      # under the SUDO_ASKPASS that extraEnv below passes to brew), activate,
      # quit BareDeck from its menu bar icon,
      # update the firmware in Elgato's app, then remove the cask again and
      # activate. Homebrew's "uninstall" cleanup removes the app and, with it,
      # its SMAppService login item (com.elgato.StreamDeck.trampoline, inside
      # the bundle). Then open BareDeck again from Applications.

      # Logitech G HUB is deliberately NOT declared. The G502 X runs from its
      # onboard memory and LinearMouse handles the rest, so G HUB has no job
      # here; it was installed once (2026-12-01) to check firmware and enable
      # Onboard Memory Mode, then removed. When firmware needs checking again,
      # add "logitech-g-hub" here, activate, update in G HUB, turn G HUB's
      # Onboard Memory Mode back ON (G HUB put the mouse in host mode before,
      # and g502-onboard refuses to write in host mode), then remove it, switch
      # the mouse off and on, and confirm `g502-onboard status` shows onboard
      # mode and the expected live DPI.
      # launchd still holds "disabled" overrides from that install, inert
      # while G HUB is absent: com.logi.ghub (gui/<uid> domain) and
      # com.logi.ghub.updater (system domain). launchd refuses to load a
      # disabled label, and `launchctl enable` only permits a future load, so
      # the re-adding change must clear both BEFORE the cask installs: an
      # activation entry that runs `launchctl enable gui/<uid>/com.logi.ghub`
      # and, as root, `launchctl enable system/com.logi.ghub.updater`. If the
      # cask is already installed by then, also `launchctl bootstrap
      # gui/<uid> /Library/LaunchAgents/com.logi.ghub.plist` and, as root,
      # `launchctl bootstrap system /Library/LaunchDaemons/com.logi.ghub.updater.plist`
      # (or reboot: launch daemons load at startup, not at login).
      # See docs/research/2026-12-01-g502-lightspeed-receiver-empty-reports.md.

      # Local, on-device voice input used on this Mac. Keeping it declared is
      # required because strict Homebrew reconciliation removes undeclared casks.
      "fluidvoice"

      # Native keyboard remapper. Home Manager owns its complete declarative
      # configuration directory; Raycast's native Hyper Key stays disabled.
      #
      # `greedy` because `upgrade = true` alone did NOT keep this current, and
      # the reason is worth writing down. `brew upgrade` SKIPS any cask marked
      # `auto_updates true` — the assumption being that the app updates itself —
      # and karabiner-elements carries that flag. Measured here on 2026-08-31:
      # `brew outdated --cask` listed nothing, while `brew outdated --cask
      # --greedy` listed karabiner-elements, with 16.1.0 installed against the
      # 16.2.0 the pinned tap defines. Its own Sparkle updater had not closed
      # that gap either, plausibly because installing its pkg needs an admin
      # prompt nobody answered. So the cask sat a version behind, silently.
      #
      # This does not make activation pull arbitrary versions. homebrew-cask is
      # a pinned flake input, so greedy can only ever move this to the version
      # flake.lock already names — the upgrade still arrives as a reviewable
      # lock bump, exactly like the note on `upgrade` below describes.
      {
        name = "karabiner-elements";
        greedy = true;
      }

      # Anthropic's terminal CLI is NOT here. It is Anthropic's self-updating
      # native install behind the launcher in modules/home/development.nix,
      # because the cask lags the release stream by days. Do not add
      # `claude-code` back, and never add the separate `claude` desktop cask
      # either.

      # cmux is NOT here. Ghostty replaced it; see modules/home/terminal.nix.

      # Open-source mouse utility, and the ONLY owner of mouse EVENTS here.
      # Home Manager owns its JSON configuration, written as a real file it can
      # still save over; ../home/login-apps.nix starts it at login. Its
      # Accessibility grant comes from the MDM privacy profile on an enrolled
      # Mac and is approved by hand only without enrollment.
      "linearmouse"

      # Media player.
      "iina"

      # Obsidian, for Markdown notes and Canvas boards (`.canvas` files are
      # open JSON Canvas). The cask installs Obsidian's own dmg from its
      # GitHub releases, sha256-pinned by the homebrew-cask lock, and links the
      # app's `obsidian` CLI. A plain auto_updates cask like chatgpt: the app
      # updates itself, so no `greedy`. Free for personal use; no Sync, Publish
      # or community plugins are declared here.
      "obsidian"

      # Archive utility. macOS unpacks zip natively but nothing else, and the
      # formats that actually arrive here — rar, 7z, multi-part archives — need
      # a real extractor. A cask rather than a nixpkgs package because this is a
      # GUI app that registers Finder file-type handlers, which a Nix-store
      # bundle outside /Applications does not do reliably on darwin.
      "keka"

      # Screenshot capture, annotation and OCR. An auto_updates cask kept
      # current by Shottr's own updater (not Sparkle). Its settings are
      # declared in ../home/shottr.nix.
      "shottr"

      # PDF editing. Reader cannot edit, which is the whole reason this is the
      # Pro cask and not `adobe-acrobat-reader`.
      #
      # Three things about this cask are unlike every other line in this file,
      # and all three are deliberate.
      #
      # 1. It is a `pkg` cask ("Acrobat/Acrobat DC Installer.pkg"), not an app
      #    bundle. Homebrew hands that to macOS's installer, which needs root.
      #    scripts/rebuild.sh already activates under sudo with SUDO_ASKPASS, so
      #    the first install may surface a dialog rather than completing
      #    silently. That is the installer asking, not a fault in this config.
      # 2. It declares `sha256 :no_check` and downloads from trials.adobe.com,
      #    so the artefact behind the pinned version string can change without
      #    the tap moving. This is the one cask here whose bytes the lock does
      #    not really pin, and Adobe — not this repository — decides that.
      # 3. NOT `greedy`, unlike karabiner-elements above. Because the cask is
      #    unversioned, greedy would re-download roughly a gigabyte from Adobe
      #    on every single activation. Its own updater (`auto_updates true`) is
      #    the right owner for a product that ships its own update service.
      #
      # Installing it does not license it. Acrobat Pro is a paid subscription:
      # the cask puts the application on disk, and editing requires signing in
      # to an Adobe account that carries an Acrobat Pro entitlement.
      #
      # NEVER UPGRADE THIS FROM A REBUILD. Requested explicitly on 2026-08-31:
      # this application is to change version only when its owner says so, not
      # as a side effect of `./scripts/update.sh` or any lock bump.
      #
      # `greedy = false` is stated rather than left to the default so the
      # intent survives someone later setting `homebrew.greedyCasks = true`,
      # which is the one change that would silently start upgrading it — a
      # per-cask value overrides that global. With greedy off, `brew upgrade`
      # skips it outright because the cask declares `auto_updates true`.
      #
      # That covers Homebrew, and Homebrew is only HALF of it. Adobe ships its
      # own updater — the ARMDC launchd services and privileged helpers under
      # /Library/PrivilegedHelperTools — which updates Acrobat on Adobe's
      # schedule with no reference to this repository at all. Turning that off
      # is a separate control; see ./adobe-updates.nix.
      {
        name = "adobe-acrobat-pro";
        greedy = false;
      }

      # No declared workload requires tailscale-app or tmux. Add either only
      # when a workload in this repository needs it, with that reason recorded.

      # The desktop app provides authentication and the CLI is a separate
      # vendor bundle; installing it does not enable secret injection.
      "1password"
      "1password-cli"
    ]
    # The mini reads the monitor's identity through the D6000S but fails DisplayPort
    # link training even at 1.62 Gb/s (kernel log, 2026-12-27). DisplayLink
    # can drive the dock's HDMI output over its working USB 3 connection.
    ++ lib.optional (host == "travel-mac" && !(local.laptop or false)) "displaylink"
    # Left off the travel Mac by its owner (2026-12-23): it has 16 GB of memory,
    # and the work happens on the Studio.
    ++ lib.optionals (host == "example-mac") [
      # OrbStack runs all Linux CI machines. It returns unused guest memory to
      # macOS (docs.orbstack.dev/efficiency), unlike the Lima VZ runner measured
      # in ../home/ci-runner-vm.nix. An auto_updates cask like chatgpt: the app
      # updates itself, so no `greedy`.
      "orbstack"

      # DeepSeek Harness, the chat and agent app used with the local oMLX
      # server (modules/home/omlx.nix). Like chatgpt: an auto_updates cask of
      # DeepSeek's own zip, kept current by the app's electron-builder updater.
      # oMLX's own `omlx launch dsh --model <id>` connects it: it writes the
      # provider route into ~/.dsh/profiles/*/cordis.patch.yml and the key
      # into the 0600 ~/.dsh/.credentials.yaml, both app-owned files.
      "deepseek-harness"

      # E-book library.
      "calibre"

      # Blender, for authoring game assets; `blender --background --python`
      # runs asset generators with Blender's own embedded Python and glTF
      # exporter. The cask installs the Blender Foundation's own arm64 dmg,
      # sha256-pinned by the homebrew-cask lock, and its command_wrapper puts
      # `blender` in Homebrew's bin. Not nixpkgs: its aarch64-darwin blender
      # 5.1.1 is not in cache.nixos.org (checked 2026-12-13), so every
      # activation after a nixpkgs bump would compile Blender from source.
      # The cask has no `auto_updates`, so `upgrade` below moves it only with
      # a reviewed homebrew-cask lock bump.
      "blender"
    ];
    masApps = { };

    onActivation = {
      extraFlags = lib.optionals unattended [ "--verbose" ];
      # Never contact Homebrew's remotes during activation. The taps are pinned
      # flake inputs and `mutableTaps` is false, so there is nothing to fetch;
      # this only suppresses an implicit `brew update`.
      autoUpdate = false;

      # Let a pkg cask's privileged installer ask for the password.
      #
      # A `pkg` cask — karabiner-elements, adobe-acrobat-pro —
      # is installed by handing the payload to /usr/sbin/installer under sudo,
      # unconditionally (Homebrew's cask/artifact/pkg.rb). Activation reaches
      # Homebrew through nix-darwin's `#!/usr/bin/env -i` script and then
      # `sudo --preserve-env=PATH`, so it arrives with no controlling terminal
      # AND no SUDO_ASKPASS. Homebrew adds sudo's -A flag only when it can see
      # that variable, so without this every pkg cask fails identically:
      #
      #   sudo: a terminal is required to read the password
      #
      # Measured here on 2026-08-31, when karabiner-elements and
      # adobe-acrobat-pro both failed that way and `brew bundle` returned
      # non-zero, which under the activation script's `set -e` aborted the
      # switch with the generation half-applied. That also corrects the note in
      # scripts/rebuild.sh recording a silent exit 0 from the 2026-08-21
      # logi-options+ failure: on these versions it is not silent, it stops the
      # rebuild.
      #
      # extraEnv is what makes this reachable. Its values are written literally
      # into the activation command line rather than inherited, so unlike an
      # exported variable they survive `env -i` and the --preserve-env
      # whitelist. ./sudo.nix's sudo.conf entry is NOT sufficient on its own:
      # that path is consulted only when -A is passed.
      #
      # Be clear about what this buys on its own. It does not make activation
      # unattended — it converts a hard failure into a password dialog. What
      # keeps that dialog from being drawn is the NOPASSWD:SETENV entry in
      # ./sudo.nix; SETENV matters because the same sudo_prefix always passes
      # -E, which sudoers refuses on an entry without that tag.
      extraEnv.SUDO_ASKPASS = lib.mkIf (!unattended) "${sudoAskpass}";
      extraEnv.NONINTERACTIVE = lib.mkIf unattended "1";

      # Give activation's brew the same user configuration directory as the
      # owner's shells. bin/brew picks HOMEBREW_USER_CONFIG_HOME from
      # XDG_CONFIG_HOME, else HOMEBREW_XDG_CONFIG_HOME, else ~/.homebrew, and
      # trust lives in trust.json there (Library/Homebrew/trust/store.rb).
      # Home Manager's xdg.enable (../home/caches.nix) exports XDG_CONFIG_HOME
      # in every shell, while activation's `env` starts brew without it, so
      # the trust activation recorded for each declared cask (nix-darwin
      # trusts casks by default) sat in ~/.homebrew/trust.json and every
      # `brew` the owner ran refused the DivMode tap's cask as untrusted.
      # --force-cleanup rewrites that store to what the Brewfile declares, so
      # a `brew trust` run by hand lasts only until the next activation.
      extraEnv.XDG_CONFIG_HOME = config.home-manager.users.${local.user}.xdg.configHome;

      # Never let activation reinstall a self-updating app over its own
      # running copy.
      #
      # Current Homebrew upgrades `auto_updates true` casks BY DEFAULT whenever
      # the app bundle on disk reports an older version than the tap — no
      # `greedy` needed (Library/Homebrew/env_config.rb,
      # HOMEBREW_UPGRADE_AUTO_UPDATES_CASKS: "This is the default unless
      # $HOMEBREW_NO_UPGRADE_AUTO_UPDATES_CASKS is set"; the comparison is
      # Cask#auto_updates_bundle_outdated? in cask/cask.rb). So every
      # `update.sh` run that moved the homebrew-cask input past the installed
      # Chrome made `brew bundle` delete /Applications/Google Chrome.app and
      # copy a fresh one in while Chrome was running.
      #
      # Observed 2026-09-17: a full update activated at 23:02; the google-chrome
      # Caskroom record and install receipt were rewritten at 23:06:54, and
      # Chrome.app's inode (723300736) falls between ChatGPT.app's and
      # calibre.app's, both replaced in the same run at 23:07 — so the bundle
      # was recreated then, under a Chrome that had been running for days.
      # (Its mtime still read Sep 16: an install preserves the dates inside the
      # dmg, which is why mtime is no evidence here.) Afterwards some tabs
      # could not load sites until Chrome was relaunched. Five later
      # activations that night, which moved no cask, left the same Chrome
      # session loading every probe — the breakage follows the bundle
      # replacement, not activation itself.
      #
      # Why only SOME tabs: reproduced 2026-09-18 on a throwaway headless copy
      # of Chrome 153. macOS Chrome execs every renderer from
      # Contents/Frameworks/…/Versions/<version>/Helpers inside its own
      # bundle. With the bundle moved away under the running browser, already
      # open tabs kept working, the first new site still loaded (Chrome holds
      # one pre-spawned spare renderer), and the next five new sites never
      # loaded — no renderer process was created after the move. An upgrade
      # replaces Versions/<old> with Versions/<new>, which is the same loss.
      # Keystone avoids it by staging the new version beside the old one and
      # switching at relaunch; a package manager that swaps the bundle cannot.
      #
      # These apps update themselves (Chrome through Keystone, ChatGPT through
      # Sparkle), so nothing is lost: Homebrew still installs them on a fresh
      # machine, and `greedy = true` on an individual cask still forces the
      # tap's version where that is wanted (karabiner-elements).
      extraEnv.HOMEBREW_NO_UPGRADE_AUTO_UPDATES_CASKS = "1";

      # Bring installed casks up to the version the pinned tap defines.
      #
      # This does NOT make activation pull arbitrary new software, which is the
      # usual reason to leave it off. `homebrew-cask` is a flake input, so the
      # only version activation can move a cask to is the one flake.lock already
      # pins. Upgrades therefore still arrive as a reviewable lock bump in git,
      # exactly like every nixpkgs change. Combined with autoUpdate = false,
      # this is nix-darwin's documented "only ever upgrade during activation".
      #
      # False means "install the pinned version, but leave anything already
      # installed stale forever" — it passes `--no-upgrade`. That stranded
      # claude-code on 2.1.222 until 2026-08-13, before it stopped being a cask. It went
      # unnoticed because every other declared cask except 1password-cli carries
      # Homebrew's `auto_updates` flag and quietly updates itself, so this
      # setting is the only thing keeping 1password-cli current.
      upgrade = true;

      # Reconcile only software managed by Homebrew. Never use "zap", which can
      # additionally remove application-associated files and user data.
      cleanup = "uninstall";
    };
  };
}
