{
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  launchd = import ../../lib/launchd.nix;
  plist = pkgs.formats.plist { };

  # THIS FILE CARRIES ONLY KEYS THAT MUST BE MANDATORY, and that is the whole
  # point of its size.
  #
  # Everything below — generating a plist, hashing it, the receipt guard, the
  # activation script, the boot reconciler — exists because of
  # `WebAppInstallForceList`. That policy is declared `RECOMMENDED_PROHIBITED`
  # in Chromium's handler list (chrome/browser/policy/
  # configuration_policy_handler_list_factory.cc), so Chrome REFUSES it at
  # recommended level with "Policy level is not supported." Mandatory policy on
  # a Mac without MDM can only come from a forced value, and the only non-MDM
  # source of forced values is /Library/Managed Preferences — the directory
  # macOS rebuilds at boot. The machinery follows from that single constraint.
  #
  # Extensions are NOT force-installed from this file any more. Upstream is
  # explicit that "if a previously force-installed app or extension is removed
  # from this list, Google Chrome automatically uninstalls it", and this file
  # is absent between every boot and the reconciler's next pass. The old
  # comment here expected Chrome to reinstall once the policy returned. That
  # did not happen on 2026-12-20: the Mac booted at 21:31:29, Chrome was
  # reopened at 21:32:11, the reconciler rewrote this file at 21:37, and at
  # 22:35 that same Chrome's chrome://policy still listed no mandatory policy
  # at all, after "Reload policies" too, while a freshly started process read
  # every key as forced (CFPreferencesAppValueIsForced). 1Password's
  # force-pinned toolbar button was gone and Chrome had started no 1Password
  # native host. Hypothesis, consistent with the 2026-10-05 note in
  # installPolicy below: a running Chrome keeps the managed preferences it
  # first read and does not see a file written later beside cfprefsd's cache.
  # Extensions therefore use Chrome's documented external-extension files
  # (see `externalExtensions` below), which live outside this directory and
  # survive boot.
  #
  # The download settings USED to ride along in here, and paid for it. They are
  # now ordinary user preferences in the `system.defaults` block below, because
  # `DownloadDirectory` is `can_be_recommended: true` upstream and its handler
  # (chrome/browser/download/download_dir_policy_handler.cc) sets the pref
  # regardless of level. Nothing wipes a user preference, so downloads no longer
  # depend on this file being present at all.
  #
  # Do not move them back. On 2026-08-31 a boot at 15:29 left this machine with
  # no download policy loaded, Chrome fell back to a stale profile preference,
  # and an 829 MB download went somewhere nobody had chosen. A key that does not
  # need to be mandatory should not be, because being mandatory here means being
  # briefly absent after every restart.

  chromePolicy = plist.generate "com.google.Chrome.plist" {
    # Never send usage statistics or crash reports to Google, and the reason
    # this must be mandatory rather than a recommended user preference: it is
    # also what suppresses the "Welcome to Google Chrome" first-run dialog.
    # chrome/browser/first_run/first_run_internal_posix.cc returns early from
    # ShouldShowFirstRunDialog() when metrics::IsMetricsReportingPolicyManaged(),
    # and that (chrome/browser/metrics/metrics_reporting_state.cc) is
    # `pref->IsManaged()` on kMetricsReportingEnabled — true only for a forced
    # value. The dialog's other checkbox, default browser, is
    # modules/home/browser.nix. The policy's own definition
    # (policy_definitions/Miscellaneous/MetricsReportingEnabled.yaml): "When
    # this policy is Disabled, anonymous reporting is disabled and no usage or
    # crash data is sent to Google. Users won't be able to change this setting."
    MetricsReportingEnabled = false;

    WebAppInstallForceList = [
      {
        # The URL Chromium itself maps the old Gmail Chrome App to for policy
        # installs (components/policy/core/common/
        # default_chrome_apps_migrator.cc). Authentication remains inside each
        # Chrome profile.
        #
        # Until that profile is signed in to Google, every Gmail URL redirects
        # to accounts.google.com, which Chrome treats as a failed load and
        # answers with a PLACEHOLDER app (chrome/browser/web_applications/jobs/
        # install_placeholder_job.cc): the policy URL as its start URL, and no
        # icon at all unless the policy gives one. That was the broken,
        # iconless Gmail.app on 2026-10-05. Chrome swaps in the real app only
        # at profile start, on a policy change, or when a tab lands on exactly
        # this URL — so after signing in, quit and reopen Chrome once. Do not
        # add Gmail by hand as well; that creates a second app.
        url = "https://mail.google.com/mail/installwebapp?usp=admin";
        default_launch_container = "window";
        # `fallback_app_name` is ignored whenever `custom_name` is set
        # (policy_definitions/.../WebAppInstallForceList.yaml), so it is gone.
        custom_name = "Gmail";
        # No custom_icon. Chrome applies one at install, then its silent
        # manifest update (commands/manifest_silent_update_command.cc, which
        # has no exception for policy icons) replaces it with Gmail's manifest
        # icons the first time the app is opened — and rebuilds the whole
        # Gmail.app to do it. Observed 2026-10-06: the policy icon applied at
        # 02:05, reverted at 02:15 when Gmail was opened. Worse, a custom_icon
        # keeps the stored icons different from the manifest, so every launch
        # rebuilt the app and wiped the Finder custom icon that
        # ../home/chrome-app-icons.nix now sets instead.
      }
    ];

    # Keeps 1Password's button on the toolbar rather than behind the puzzle
    # menu. `force_pinned` is one of the three `toolbar_pin` values in the
    # policy's schema (policy_definitions/Extensions/ExtensionSettings.yaml:
    # force_pinned, default_unpinned, default_pinned); force means the user
    # cannot unpin it. Only the pin rides here: losing it for one boot costs a
    # toolbar position, never the extension.
    ExtensionSettings.aeblfdkhhhdcdjpifhhbdiojplfjncoa.toolbar_pin = "force_pinned";
  };
  # Extensions every Chrome profile on this Mac gets, through Chrome's
  # external-extension files (developer.chrome.com/docs/extensions/how-to/
  # distribute/install-extensions, "Using a preferences file"): one
  # `<id>.json` naming the Web Store update URL in
  # /Library/Application Support/Google/Chrome/External Extensions, read only
  # when every directory on that path is root-owned, group admin or wheel, not
  # world-writable and not a symlink. macOS leaves that directory alone at
  # boot, unlike /Library/Managed Preferences (see the top of this file).
  # Chrome asks once in its menu before enabling an extension added this way.
  externalExtensions = {
    # Loom — Screen Recorder & Screen Capture. The id Chrome itself had
    # installed under ~/Library/Application Support/Google/Chrome/Default/
    # Extensions on 2026-09-06 (manifest name "Loom – Screen Recorder &
    # Screen Capture").
    liecbddmkiiihnedobmlmillhodjkdmb = "https://clients2.google.com/service/update2/crx";

    # 1Password – Password Manager, the browser half of the `1password` cask
    # in ./homebrew.nix. The id the Chrome Web Store serves that title under
    # (chromewebstore.google.com/detail/aeblfdkhhhdcdjpifhhbdiojplfjncoa,
    # checked 2026-10-05). Unlocking it, or linking it to the desktop app,
    # stays a step inside 1Password.
    aeblfdkhhhdcdjpifhhbdiojplfjncoa = "https://clients2.google.com/service/update2/crx";
  };
  externalExtensionsDir = "/Library/Application Support/Google/Chrome/External Extensions";
  installExternalExtension =
    id: updateUrl:
    let
      file = pkgs.writeText "${id}.json" (builtins.toJSON { external_update_url = updateUrl; });
      target = "${externalExtensionsDir}/${id}.json";
    in
    ''
      # Create it when absent, accept it when identical, refuse anything else:
      # a different file at this path was not written by nix-config.
      if [ ! -e ${lib.escapeShellArg target} ] && [ ! -L ${lib.escapeShellArg target} ]; then
        /usr/bin/install -o root -g wheel -m 0644 ${file} ${lib.escapeShellArg target}
      elif [ -L ${lib.escapeShellArg target} ] || ! /usr/bin/cmp -s ${file} ${lib.escapeShellArg target}; then
        echo "Refusing to replace ${target}, which nix-config did not write" >&2
        exit 1
      fi
    '';

  policyHash = builtins.hashFile "sha256" chromePolicy;
  policyPath = "/Library/Managed Preferences/com.google.Chrome.plist";
  receiptPath = "/Library/Managed Preferences/.nix-config-com.google.Chrome.sha256";

  # ONE installer, run from TWO places: activation, and a boot-time daemon.
  #
  # The daemon is not belt-and-braces, it is the only reason the policy is
  # still there tomorrow. macOS owns /Library/Managed Preferences and rebuilds
  # it at boot from the installed configuration profiles; a plist put there by
  # hand is not backed by a profile, so it is discarded. Measured on this Mac
  # on 2026-08-21: the plist was written at 14:00, the Mac booted at 14:09:02,
  # and by 14:10 the directory had been rewritten with the plist gone. The
  # dotfile receipt beside it survived, because the rebuild only replaces the
  # managed plists it knows about.
  #
  # That has two consequences this module previously got wrong:
  #
  # 1. Every reboot silently dropped the Gmail PWA policy until the next
  #    rebuild. Nothing reported it; Chrome simply stopped being managed.
  # 2. Receipt-without-policy is the NORMAL state after any reboot, not
  #    evidence of tampering — and the old code treated it as fatal, so the
  #    first rebuild after any restart aborted with "Refusing to trust an
  #    orphaned Chrome policy receipt". That is a self-inflicted outage: the
  #    guard fired on a condition macOS creates on purpose.
  #
  # The alternative is a real .mobileconfig configuration profile, which would
  # be both mandatory AND boot-durable — but a non-MDM profile has to be
  # approved by hand in System Settings on every machine, which is exactly the
  # manual step docs/setup/new-mac.md exists to eliminate. Writing to
  # /Library/Preferences instead would survive boot but only ever be a
  # RECOMMENDED policy — Chromium's own Mac guide says so plainly — and a
  # recommendation is not what "downloads go here, and that is not yours to
  # change" means.
  installPolicy = shell.writeShellApplication {
    name = "install-chrome-managed-policy";
    text = ''
      policyPath=${lib.escapeShellArg policyPath}
      receiptPath=${lib.escapeShellArg receiptPath}
      expectedHash=${lib.escapeShellArg policyHash}

      # `activation` when run by a rebuild; the boot reconciler passes nothing.
      mode="''${1:-reconcile}"

      # cfprefsd caches managed preferences and does not notice a file written
      # beside it: after the 1Password extension was added on 2026-10-05, the
      # file listed it while CFPreferences still returned only Loom, and a
      # Chrome restarted three minutes later installed nothing. Every cfprefsd
      # is restarted, root's and each user's, because a user's instance hands
      # out what it last received from root's. launchd restarts them on demand.
      #
      # ONLY during a rebuild someone started. The owner's rule (2026-10-06):
      # nothing on this Mac is restarted by a background job, so the 5-minute
      # reconciler never does this, even when the cache is stale.
      flushPreferencesCache() {
        if [ "$mode" = activation ]; then
          /usr/bin/killall cfprefsd 2>/dev/null || true
        fi
      }

      if [ -L "$policyPath" ] || [ -L "$receiptPath" ]; then
        echo "Refusing to replace a symlink at $policyPath or $receiptPath" >&2
        exit 1
      fi

      # A policy file that IS present still has to prove it is ours before we
      # overwrite it. This is the tamper check that still means something:
      # another administrator or management tool putting a real profile here
      # must win, not be clobbered on the next rebuild.
      if [ -e "$policyPath" ]; then
        if [ ! -f "$policyPath" ] || [ ! -f "$receiptPath" ]; then
          echo "Refusing to overwrite unmanaged Chrome policy at $policyPath" >&2
          exit 1
        fi

        recordedHash=$(/bin/cat "$receiptPath")
        actualHash=$(/usr/bin/shasum -a 256 "$policyPath" | /usr/bin/awk '{ print $1 }')
        if [ "$recordedHash" != "$actualHash" ]; then
          echo "Refusing to overwrite Chrome policy changed outside nix-config" >&2
          exit 1
        fi

        if [ "$recordedHash" = "$expectedHash" ]; then
          # The file is right, but Chrome reads it through cfprefsd's cache,
          # which can still hold an earlier version (see
          # ./chrome-policy-current.js). A rebuild flushes that too, or a
          # policy written while the cache was warm never reaches Chrome.
          if [ "$mode" = activation ] \
            && [ "$(/usr/bin/osascript -l JavaScript ${./chrome-policy-current.js} "$policyPath")" != current ]; then
            flushPreferencesCache
          fi
          exit 0
        fi
      fi

      # Deliberately NO orphaned-receipt branch. See the note above: after a
      # reboot the receipt outlives the policy every single time.
      /bin/mkdir -p "/Library/Managed Preferences"
      /usr/bin/install -m 0644 ${chromePolicy} "$policyPath.new"
      /bin/mv -f "$policyPath.new" "$policyPath"
      /usr/bin/printf '%s\n' "$expectedHash" > "$receiptPath.new"
      /bin/chmod 0644 "$receiptPath.new"
      /bin/mv -f "$receiptPath.new" "$receiptPath"
      flushPreferencesCache
    '';
  };
in
{
  # Where downloads land, as an ordinary user preference rather than a policy.
  #
  # nix-darwin runs this as `defaults write com.google.Chrome …` for the primary
  # user, so it lands in ~/Library/Preferences/com.google.Chrome.plist. Chrome
  # reads policy from that domain too — PolicyLoaderMac::Load() uses
  # CFPreferencesCopyAppValue, which searches the whole domain chain — and
  # applies it at RECOMMENDED level, because CFPreferencesAppValueIsForced is
  # false there. chrome://policy shows it as source Platform, level Recommended.
  #
  # Recommended is enough for these two keys and is NOT enough for the PWA; that
  # asymmetry is the entire reason this module is split in two. See the note at
  # the top.
  #
  # `DefaultDownloadDirectory` is deliberately not the key used. It carries
  # `can_be_mandatory: false` upstream, and `DownloadDirectory` overrides it
  # anyway. The prompt key is `PromptForDownloadLocation` — there is no
  # `PromptForDownload`, and a plausible wrong name would be discarded in
  # silence, because Chrome drops unrecognised policy keys without complaint.
  #
  # The one thing recommended level costs: a value the user has already set in
  # Chrome's own settings shadows this one, because a user store outranks the
  # recommended store. Changing local.downloadsDirectory therefore does not move
  # a profile that has its own `download.default_directory` — change it once in
  # Chrome's UI as well, or delete that key from the profile's Preferences JSON.
  #
  # Read from local.nix because it names a volume on this machine.
  # modules/home/downloads.nix owns creating it; dock.nix pins the same value.
  system.defaults.CustomUserPreferences."com.google.Chrome" = {
    DownloadDirectory = local.downloadsDirectory;
    PromptForDownloadLocation = false;
  };

  # Chrome's real PWA installer is profile-owned, but its machine policy is
  # system state. The receipt keeps activation from overwriting a policy file
  # created or later changed by another administrator or management tool.
  system.activationScripts.extraActivation.text = lib.mkAfter ''
    ${lib.getExe installPolicy} activation

    for dir in "/Library/Application Support/Google" "/Library/Application Support/Google/Chrome" ${lib.escapeShellArg externalExtensionsDir}; do
      if [ -L "$dir" ]; then
        echo "Refusing to use a symlink at $dir for Chrome's external extensions" >&2
        exit 1
      fi
      if [ ! -d "$dir" ]; then
        /usr/bin/install -d -o root -g wheel -m 0755 "$dir"
      fi
    done
    ${lib.concatStrings (lib.mapAttrsToList installExternalExtension externalExtensions)}
  '';

  # Re-assert at boot, because macOS has just thrown the policy away.
  #
  # RunAtLoad ALONE DOES NOT DO THIS, and the original claim here — that a
  # daemon running during boot "wins that race comfortably" — was measured false
  # on 2026-08-31. The Mac booted at 15:29:41 and launchd registered this daemon
  # at 15:31:45, yet by 16:52 the policy file was gone while Chrome had fallen
  # back to a profile preference pointing at a directory this repository stopped
  # naming days earlier. The proof of the ordering is the receipt's mtime: it
  # still read 2026-08-27, so the installer had taken its "policy present and
  # hash matches, nothing to do" early exit rather than rewriting anything. That
  # is only possible if the policy was STILL THERE when the daemon ran. macOS
  # rebuilt the directory afterwards.
  #
  # So the daemon does not lose the race by starting late; it loses by running
  # ONCE, before the wipe it exists to repair. A one-shot cannot fix damage that
  # happens after it exits, whichever order the two land in.
  #
  # StartInterval turns it into a reconciler, which is the same shape
  # modules/home/network-shares.nix already uses for exactly the same class of
  # problem — state owned by macOS that disappears without notice. The cost of a
  # poll is nil: the installer hashes one small file and exits when it matches,
  # so the steady state is a stat and a shasum every five minutes. Sixty seconds
  # would narrow the window further, but Chrome reads policy only at launch, and
  # login plus a browser start is minutes of real time after boot.
  launchd.daemons.chrome-managed-policy = {
    serviceConfig = {
      ProgramArguments = launchd.ifStoreMounted [ (lib.getExe installPolicy) ];
      RunAtLoad = true;
      StartInterval = 300;
      StandardErrorPath = "/var/log/nix-config-chrome-policy.log";
    };
  };
}
