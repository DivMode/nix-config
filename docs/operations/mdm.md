# Application privacy permissions

[Apple Business](apple-business.md) (the MDM) sends the **Local application permissions**
profile to each [enrolled Mac](../setup/abm.md#set-up-a-mac) through its built-in device
management. Review the [privacy policy](../../modules/darwin/mdm/privacy.nix)
before enrollment.

Both profiles give every app this repository installs the same 19 services,
including Full Disk Access, Accessibility and access to personal data. Those
are all the services Apple lets a profile allow without naming a second app.
The signed launch agent parent and the T3 launcher get them too, and on the
travel Mac so does the setup package's own copy of the launch agent parent.
Acrobat gets them only on the travel Mac, where setup installs it fresh from
the cask: a grant checks who signed an app's main program, not the files
beside it. Actual use of these permissions by each application is unconfirmed.

[apps.nix](../../modules/darwin/mdm/apps.nix) lists the apps and the signed
identities behind them. The same list enables each app's notifications and
approves its login items, background helpers and system extensions. A Homebrew
cask without an entry there fails the build, and `null` marks a cask that
installs no app. Four programs get no permissions because nothing stable
identifies them: Herdr Server, Playwright's headless browser, the Gmail app
Chrome creates and the setup window are signed ad hoc. Gmail's notifications
are still enabled.

Both profiles allow just one Apple Events pairing. The T3 launcher can
send events to ChatGPT's computer-use service.
All members of `staff` can run jobs under the signed parent. Keep untrusted
accounts out of that group.

Both profiles bypass the screen capture alert. The single **nix-config
travel-mac** setting also enables Cloudflare One alerts and background
services. Its managed preferences carry the launcher's signing requirement,
expected login, setup keys and WARP settings. Keep profile output private. The
Studio profile contains none of these travel preferences.

Apple Business accepts a profile of
[less than 1 MB](https://support.apple.com/guide/business/custom-configuration-axmcf4de99c4/web).
The travel profile is about 0.56 MB and the Studio's 0.53 MB. Each identity
adds about 10 KB.

## Prompts a profile cannot answer

Activation removes two more prompts, because no profile key covers them:

- **Password boxes for privileged helpers.**
  [authorization-rights.nix](../../modules/darwin/authorization-rights.nix) lets
  an administrator's app install its own helper, as OrbStack does, without
  asking for the password. Any program running as an administrator can then
  install a root helper without a box. That adds no new power here, because
  [sudo.nix](../../modules/darwin/sudo.nix) already gives the owner's account
  root without a password. A macOS update may restore the box until the next
  rebuild.
- **"Downloaded from the internet" warnings.** Homebrew marks each app it
  installs. [homebrew.nix](../../modules/darwin/homebrew.nix) removes the mark
  from a declared app only while its signature matches `apps.nix`.

## Travel setup choices

The same setting requests [Setup Assistant skips](https://developer.apple.com/documentation/devicemanagement/skipkeys)
on macOS 15 and later. Only screens still ahead when it arrives can be
affected. The initial language and region can precede enrollment. On
macOS 15.4 and later the transfer screen can remain visible even with
migration restricted. The accessibility skip is for additional users.
[Auto Advance](https://support.apple.com/guide/deployment/dep73069dd57/web)
requires an active Ethernet connection for initial setup and instructions
from the enrollment service before the Mac receives this profile. Specify
English and US region there. To reach the login window without creating an
account by hand, that service also needs to provision a managed administrator
and skip local account creation. At the login window someone still signs in.
On Wi-Fi, individual screens can be skipped after enrollment. Apple's
[Return to Service](https://developer.apple.com/documentation/devicemanagement/returning-a-managed-device-to-service)
does not support macOS. Keep the working installation until independent
access after a reset has been verified.

Leave Location Services and Screen Time visible so the owner can turn them
on. Tracking also requires Find My Mac. Keep the personal Apple Account,
security and update choices available. After login, the travel configuration
requests Dark appearance, US region, automatic downloads and installation
of macOS updates. Only unattended setup seeds English and the U.S. keyboard.
Verify dictation language and update status on the Mac. These local defaults
cannot select earlier questions.

Travel disables Siri, automatic diagnostic submissions and Apple Intelligence
reports. It requests skips for Siri, analytics, Apple Intelligence, Apple
Account, biometric setup and optional appearance screens. Skipping account
setup leaves Find My to be configured after login.
[Apple documents automatic enablement](https://support.apple.com/en-gb/121011)
if the Intelligence pane is shown. Skipping it later cannot turn off a
previously enabled switch. Check **System Settings → Apple Intelligence &
Siri** on an existing login. The profile also restricts writing and image
tools, Genmoji, Mail summaries and replies, Notes transcription and summaries,
Safari summaries and external intelligence integrations. These are individual
[restrictions](https://developer.apple.com/documentation/devicemanagement/restrictions)
that Apple deprecated in macOS 26.4. Verify effective behavior on the target
release. There is no global off switch in this profile.

## Agent checks

Agents may run only read subcommands of `sfltool` and `profiles`, always as
`sudo -n /usr/bin/<tool> <read> ...`. Running `sfltool` without root can
prompt for an administrator password. Installing or removing profiles and
opening a `.mobileconfig` can prompt for approval. Leave profile management
to Apple Business.

| Tool | Allowed reads |
| --- | --- |
| `sfltool` | `dumpbtm`, `dump`, `list-info`, `csinfo` |
| `profiles` | `show`, `list`, `status` |

The [passwordless sudo entry](../../modules/darwin/sudo.nix) lets these
reads run as root. `-n` makes sudo fail instead of prompting. If a read
fails, stop and report the exact error to the lead and the owner. Never
retry without `-n` or by another route. The rebuild checks
`sudo -n /usr/bin/true` before building.

Claude Code and Codex enforce this rule through their command hook.
Every agent shell also puts [stand-ins](../../ai/shell-guard/bin/agent-privileged)
first on PATH to refuse bare commands and attempts to open a
`.mobileconfig`. Antigravity lacks the command hook (issue #477), so
using a full path without sudo can still prompt there.

## Verification and remaining prompts

Check enrollment with `sudo -n /usr/bin/profiles status -type enrollment`.
Run `sudo -n /usr/bin/profiles show -type configuration` and look for
`org.nix-config.agent-launcher.privacy`. Test the actual jobs before
leaving the Mac unattended.

Apple does not let a profile grant the following, so an app can still ask for
them once. The first four rows come from Apple's
[privacy payload](https://github.com/apple/device-management/blob/release/mdm/profiles/com.apple.TCC.configuration-profile-policy.yaml)
(release 27.3).

| Permission | What Apple allows |
| --- | --- |
| Camera, microphone | A profile can only deny them. |
| Screen recording, input monitoring | A profile can deny them or let a standard user approve them. Bypassing the screen capture alert does not grant recording. |
| Automation (Apple Events) | Each rule must name one sending and one receiving app. No rule covers every receiver. |
| Location, Developer Tools | The payload has no key for them. |
| Local network | [Apple's TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) says device management cannot configure it. |

macOS 27 deprecates the Accessibility, Bluetooth and speech recognition keys in
favor of
[app settings](https://github.com/apple/device-management/blob/release/declarative/declarations/configurations/app.settings.yaml).
Those only suggest an answer, and the user still confirms once per app. The old
keys still grant access. For Accessibility, macOS 27 shows a notification for
each app when the profile arrives. It needs no answer.
