# Chrome's mandatory policy and its extensions. Two deliveries
# share it: ./chrome.nix writes files on the Studio, which no MDM manages, and
# ./mdm/privacy.nix puts it in the travel Mac's Apple Business profile.
let
  webStore = "https://clients2.google.com/service/update2/crx";
in
rec {
  extensions = {
    # Loom — Screen Recorder & Screen Capture. The id Chrome itself had
    # installed under ~/Library/Application Support/Google/Chrome/Default/
    # Extensions on 2026-09-06 (manifest name "Loom – Screen Recorder &
    # Screen Capture").
    liecbddmkiiihnedobmlmillhodjkdmb = webStore;

    # 1Password – Password Manager, the browser half of the `1password` cask
    # in ./homebrew.nix. The id the Chrome Web Store serves that title under
    # (chromewebstore.google.com/detail/aeblfdkhhhdcdjpifhhbdiojplfjncoa,
    # checked 2026-10-05). Unlocking it, or linking it to the desktop app,
    # stays a step inside 1Password.
    aeblfdkhhhdcdjpifhhbdiojplfjncoa = webStore;
  };

  # The owner's other extensions, from the Studio's chrome://extensions on
  # 2026-12-22, each id checked in the Chrome Web Store that day. Only the profile
  # installs them. On the Studio they were added by hand, and no file repeats
  # them there: Chrome holds an extension that comes from a file for approval.
  switchable = {
    bgnkhhnnamicmpeenaelnjfhikgbkllg = webStore; # AdGuard AdBlocker
    # Claude, for `claude --chrome`. Both must be signed in to the same claude.ai
    # account and organization. Don't declare its native messaging host file:
    # Claude Code installs that itself (code.claude.com/docs/en/chrome).
    fcoeoabgfenejglbffodgkkbkcdhcgfn = webStore;
    hehggadaopoacecdllhhajmbjkdcmajg = webStore; # ChatGPT
    inlikjemeeknofckkjolnjbpehgadgge = webStore; # Distill Web Monitor
    lmjnegcaeklhafolokijcfjliaokphfk = webStore; # Video Download Helper
    neebplgakaahbhdphmkckjjcegoiijjo = webStore; # Keepa - Amazon Price Tracker
  };

  policy = {
    # Never send usage statistics or crash reports to Google, and the reason
    # this must be mandatory rather than a recommended user preference: it is
    # also what suppresses the "Welcome to Google Chrome" first-run dialog.
    # chrome/browser/first_run/first_run_internal_posix.cc returns early from
    # ShouldShowFirstRunDialog() when metrics::IsMetricsReportingPolicyManaged(),
    # and that (chrome/browser/metrics/metrics_reporting_state.cc) is
    # `pref->IsManaged()` on kMetricsReportingEnabled — true only for a forced
    # value. The dialog's other checkbox, default browser, is
    # modules/home/browser.nix. On a Mac without MDM, such as the Studio,
    # Chrome ignores this policy (FilterSensitivePolicies in policy_loader_mac.mm; seen
    # in chrome://policy with Chrome 159, 2026-12-23). The policy's own definition
    # (policy_definitions/Miscellaneous/MetricsReportingEnabled.yaml): "When
    # this policy is Disabled, anonymous reporting is disabled and no usage or
    # crash data is sent to Google. Users won't be able to change this setting."
    MetricsReportingEnabled = false;

    # The owner's password manager is 1Password, so Chrome's own is off. Chrome then
    # saves no new passwords or passkeys in it; ones it already holds still work
    # (policy_definitions/PasswordManager/PasswordManagerEnabled.yaml, and
    # PasswordManagerPasskeysEnabled.yaml, which then needs no value of its own).
    # Mandatory, although Chrome also takes it as a recommendation: a value set
    # in Chrome's own settings would outrank that (see ./chrome.nix).
    PasswordManagerEnabled = false;

    # Without this Chrome may send a new passkey straight to iCloud Keychain
    # (policy_definitions/Miscellaneous/CreatePasskeysInICloudKeychain.yaml).
    # False only changes the default: Chrome can still list iCloud Keychain.
    # Apple's side, "Passwords" in System Settings > General > AutoFill &
    # Passwords, stays a click by hand. Don't use the profile key
    # allowPasswordAutoFill for it: 1Password names it as one that can stop its
    # own AutoFill too (support.1password.com/macos-autofill).
    CreatePasskeysInICloudKeychain = false;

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
        # this URL. ../home/chrome-app-icons.nix then puts it where the
        # stand-in was. Do not add Gmail by hand as well; that creates a second app.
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
    # cannot unpin it.
    ExtensionSettings.aeblfdkhhhdcdjpifhhbdiojplfjncoa.toolbar_pin = "force_pinned";
  };

  # Only for delivery by MDM. `force_installed` and `normal_installed` both
  # "automatically install the extension without user interaction"
  # (support.google.com/chrome/a/answer/9867568), so nobody has to approve it in
  # Chrome's menu. The first cannot be removed, the second can be switched off.
  #
  # Chrome uninstalls a force-installed extension that leaves the list (see
  # ./chrome.nix). macOS is expected to put a profile's settings back before
  # Chrome starts after a boot, which nobody has measured here. If Chrome ever
  # starts first, it removes the extensions with their local data, and they may
  # stay away until Chrome is quit and reopened: on 2026-12-20 a running Chrome
  # did not pick up a late policy file (./chrome.nix). That would show as Loom or
  # 1Password missing, or asking for a new sign-in, after a restart.
  managed = policy // {
    ExtensionSettings =
      builtins.mapAttrs (
        id: update_url:
        {
          installation_mode = "force_installed";
          inherit update_url;
        }
        // policy.ExtensionSettings.${id} or { }
      ) extensions
      // builtins.mapAttrs (_: update_url: {
        installation_mode = "normal_installed";
        inherit update_url;
      }) switchable;
  };
}
