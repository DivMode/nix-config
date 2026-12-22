# Application privacy permissions

[Apple Business](apple-business.md) (the MDM) sends the **Local application permissions**
profile to each [enrolled Mac](../setup/abm.md#set-up-a-mac) through its built-in device
management. Review the [privacy policy](../../modules/darwin/mdm/privacy.nix)
before enrollment.

Both profiles request 19 services, including Full Disk Access, Accessibility
and access to personal data, for the signed launch agent parent, the T3
launcher, T3 Code, Ghostty, Raycast, ChatGPT, its computer-use service,
Fluid, BareDeck and Chrome. The travel profile intentionally requests all
19 services for Karabiner's core service, LinearMouse and Shottr too, and for
the setup package's own copy of the launch agent parent, which only root can run.
On the Studio those three helpers get only Accessibility. Actual use of
these permissions by each application is unconfirmed.

Both profiles allow just one Apple Events pairing. The T3 launcher can
send events to ChatGPT's computer-use service.
All members of `staff` can run jobs under the signed parent. Keep untrusted
accounts out of that group.

Both profiles bypass the screen capture alert, enable notifications for
seven apps, approve managed login items and allow Karabiner's virtual HID
system extension. The single **nix-config travel-mac** setting also enables
Cloudflare One alerts and background services. Its managed preferences
carry the launcher's signing requirement, expected login, setup keys and
WARP settings. Keep profile output private. The Studio profile contains
none of these travel preferences.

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

The TCC payload can only deny camera and microphone access. Screen
recording and input monitoring still need interactive approval. Bypassing
the screen capture alert does not grant recording permission.
Automation grants need a specific receiving application. Playwright's
ad-hoc signed headless browser has no stable requirement or protected
installation path.
