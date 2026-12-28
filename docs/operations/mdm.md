# Application privacy permissions

[Apple Business](apple-business.md) (the MDM) sends the **Local application permissions**
profile to each [enrolled Mac](../setup/abm.md#set-up-a-mac) through its built-in device
management. Review the [privacy policy](../../modules/darwin/mdm/privacy.nix)
before enrollment.

Both profiles give the shared apps the same 19 services,
including Full Disk Access, Accessibility and access to personal data. Those
are all the services Apple lets a profile allow without naming a second app.
The signed launch agent parent and the T3 launcher get them too, and on the
travel Mac so does the setup package's own copy of the launch agent parent.
Acrobat gets them only on the travel Mac, where setup installs it fresh from
the cask: a grant checks who signed an app's main program, not the files
beside it. Screen recording and input monitoring stay off until a person turns
them on for an app, but the profile lets them do it without a password. Actual
use of these permissions by each application is unconfirmed.

[apps.nix](../../modules/darwin/mdm/apps.nix) lists the apps and the signed
identities behind them. The same list enables each app's notifications and
approves its login items, background helpers and system extensions. A Homebrew
cask without an entry there fails the build, and `null` marks a cask that
installs no app. Four programs get no permissions because nothing stable
identifies them: Herdr Server, Playwright's headless browser, the Gmail app
Chrome creates and the setup window are signed ad hoc. Gmail's notifications
are still enabled. The [list beside the
apps](apple-business.md#the-list-beside-the-apps) reads what it needs through the
agent launcher.

Leave DisplayLink Manager off the mini. The [Dell D6000S](https://dl.dell.com/manuals/all-products/esuprt_electronics_accessories/esuprt_electronics_accessories_pc_tablet/dell-universal-dock-d6000s_user%27s-guide_en-us.pdf#page=4)
uses DisplayPort Alt Mode for HDMI over USB-C without the driver. With the
driver, the dock can route that same HDMI port through USB graphics, which
[requires Screen Recording](https://support.displaylink.com/knowledgebase/articles/2024872-displaylink-manager-first-time-configuration).
If native video fails, check the USB-C video link. The keyboard and mouse
can work even when that link is down.

Both profiles allow just one Apple Events pairing. The T3 launcher can
send events to ChatGPT's computer-use service.
All members of `staff` can run jobs under the signed parent. Keep untrusted
accounts out of that group.

Both profiles bypass the screen capture alert. The single **nix-config
travel-mac** setting also enables Cloudflare One alerts and background
services. Its managed preferences carry the launcher's signing requirement,
expected login, setup keys, WARP settings, Raycast's first-launch settings and
[Chrome's policy](../../modules/darwin/chrome-policy.nix), which installs and
turns on the declared extensions. Keep profile output private. The Studio
profile contains none of these travel preferences.

Apple Business accepts a profile of
[less than 1 MB](https://support.apple.com/guide/business/custom-configuration-axmcf4de99c4/web).
The travel profile is about 0.61 MB and the Studio's 0.57 MB. Each identity
adds about 11 KB.

## Prompts a profile cannot answer

This repository removes two more kinds of prompt, because no profile key covers
them:

- **Administrator password boxes.** See the next section.
- **"Downloaded from the internet" warnings.** Homebrew marks each app it
  installs. [homebrew.nix](../../modules/darwin/homebrew.nix) removes the mark
  from a declared app only while its signature matches `apps.nix`. For what the
  owner downloads by hand, the travel Mac runs
  [download-marks.nix](../../modules/darwin/download-marks.nix) each time
  something arrives directly in Applications, Downloads or on the Desktop. It
  removes the mark from an app, disk image or installer package that macOS's own
  Gatekeeper check accepts. The rest keeps its mark, and macOS asks or refuses as
  usual, for example for an app its maker never had notarized. The warning can
  also appear for an app opened within a second or two of arriving, for one opened
  inside a disk image that Apple has not notarized itself, and for downloads saved
  anywhere else.

### Administrator password boxes

[authorization-rights.nix](../../modules/darwin/authorization-rights.nix) lets
whoever is logged in as an administrator pass every macOS box that only asks
for an administrator's password. Someone logged in with an ordinary account
still gets the box.

| No password for an administrator | Still asks |
| --- | --- |
| Installing software, helper tools and system extensions | Login window, screen lock, fast user switching |
| An app that wants to run something as administrator | FileVault and encrypted disks |
| Locked parts of System Settings, such as Users & Groups, Network and Sharing | Keychains, including the system keychain |
| Moving or deleting protected files in Finder | Trusting a certificate |
| Screen recording and input monitoring for a declared app, on an enrolled Mac (the profile does that) | Other switches in Privacy & Security: they also want the right to a FileVault key (a test Mac, 2026-12-23) |
| Quitting another account's process, or attaching a debugger | Device management's own enroll and unenroll requests, but see "Removing a profile" below |
| Changing VPN, network or content filter settings | Anything that needs the real password or the account's owner, such as Touch ID settings and Safari's saved passwords |
| Opening an app Gatekeeper blocked | Restarting while someone else is logged in |

Two kinds of administrator box also stay. macOS refuses changes to its catch-all
rules, which cover any request that no named rule matches. Rules that an app
adds itself are left alone, because the app puts its own rule back. Those are
the boxes for profiling or stopping a process in Instruments, for updating the
developer disk images Xcode shares, for UniFi Endpoint's remote desktop and its
certificate in the system keychain, and for overriding Apple's parental
controls.

The table follows Apple's rules and prompt texts. Which boxes really stop is
unconfirmed until someone tries them on each Mac.

**The trade-off.** Any program running in an administrator's login session can
now change system settings, install software and get root without asking.
[sudo.nix](../../modules/darwin/sudo.nix) already gives the owner's account root
without a password, so this mostly removes a question, not a barrier. Two boxes
need a closer look:

- **Screen recording and input monitoring.** No command grants these, even for
  root. With the profile, whoever can click on the screen can turn them on for a
  declared app, and that includes an agent that controls the screen.
- **Removing a profile.** System Settings asks for this under the same name
  (`system.privilege.admin`) as every app that wants to run something as
  administrator, so that box goes too, possibly also for the profile that keeps
  the Mac enrolled. That comes from reading the program in macOS 27.0.1, not
  from trying it. The box protected little: root can already run
  `profiles remove`.

Activation reads the rules from the Mac itself and changes nothing if the
login, screen lock, FileVault, keychain or device management rules depend on
one it changes or has changed. Apps can edit those rules: ChatGPT's computer use adds
itself to the screen unlock, and
[computer-use.nix](../../modules/darwin/computer-use.nix) has it do so. A macOS
update can bring a box back until the next rebuild. To list the decision for every
rule without changing any:

```sh
cargo run --manifest-path modules/darwin/authorization-rights/Cargo.toml -- --dry-run
```

**Going back.** Removing the module does not restore Apple's rules. Remove its
import from [default.nix](../../modules/darwin/default.nix), rebuild, then run
`sudo /usr/bin/security authorizationdb reset`. That deletes the Mac's copy of
the rules, and macOS builds a new one from Apple's list. It also drops what
other apps added, so they have to add it again. Nobody has run it on these Macs
yet.

## Travel setup choices

The same setting requests [Setup Assistant skips](https://developer.apple.com/documentation/devicemanagement/skipkeys)
on macOS 15 and later. Only screens still ahead when it arrives can be
affected. The initial language and region can precede enrollment. On
macOS 15.4 and later the transfer screen stays, and only its choices are
blocked. Since macOS 26 it is [skipped after a reset](https://support.apple.com/124963)
that the management service started itself. Read
[what to check first](../setup/abm.md#if-the-mac-has-been-reset). The
accessibility skip is for additional users.
[Auto Advance](https://support.apple.com/guide/deployment/dep73069dd57/web)
requires an active Ethernet connection for initial setup and instructions
from the enrollment service before the Mac receives this profile. Specify
English and US region there. To reach the login window without creating an
account by hand, that service also needs to provision a managed administrator
and skip local account creation. At the login window someone still signs in.
Apple's built-in service offers neither: its
[guide](https://support.apple.com/guide/business/toc) and
[release notes](https://support.apple.com/guide/business/release-notes-axm357705f83/web)
name no such setting (checked 2026-12-22). So here Ethernet does not make setup
hands-free, and a person creates the account. Individual screens can be skipped
after enrollment. Apple's
[Return to Service](https://developer.apple.com/documentation/devicemanagement/returning-a-managed-device-to-service)
does not support macOS. Keep the working installation until independent
access after a reset has been verified.

The terms, update and Screen Time screens are skipped. The Location Services
screen is not, because skipping it brings up a time zone screen instead, and
macOS 27.3.1 then switches Location Services and the automatic time zone off,
even if both were on before. The time zone screen has [no
key](https://github.com/apple/device-management/blob/release/other/skipkeys.yaml)
to skip it. Once somebody ticks the box on the Location Services screen, both
are on and the time zone screen stays away (log of a test Mac, 2026-12-23).
[Activation](../../modules/darwin/location.nix) turns both on for somebody who
missed the box. Tracking also requires Find My Mac. Screen Time stays off: Apple
documents no way to turn it on for somebody, and it is not needed. The FileVault screen is
skipped too. Apple's
[own configuration](apple-business.md#signing-and-portal-registration) should
turn FileVault on. Apple does not say when, and macOS may ask at a later
login or logout. Check `fdesetup status` after setup. FileVault covers macOS's own
volumes only. The `Data` volume has no encryption of its own. Neither does the
Nix volume: its installer encrypts it only when FileVault is already on, and
setup runs before anybody can turn it on. Setup turns the
screen dark while Apple's last screens are still up and again at the first
login, because a written setting counts only from the login after it. The travel
configuration requests US region, automatic downloads and installation
of macOS updates, and automatic App Store updates. Only unattended setup
seeds English and the U.S. keyboard. Verify dictation language and update
status on the Mac. These local defaults cannot select earlier questions.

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
| Screen recording, input monitoring | A profile can deny them or let any user approve them without an administrator's password, which this one does. Bypassing the screen capture alert does not grant recording. |
| Automation (Apple Events) | Each rule must name one sending and one receiving app. No rule covers every receiver. |
| Location, Developer Tools | The payload has no key for them. |
| Local network | [Apple's TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) says device management cannot configure it. |

macOS 27 deprecates the Accessibility, Bluetooth and speech recognition keys in
favor of
[app settings](https://github.com/apple/device-management/blob/release/declarative/declarations/configurations/app.settings.yaml).
Those only suggest an answer, and the user still confirms once per app. The old
keys still grant access. For Accessibility, macOS 27 shows a notification for
each app when the profile arrives. It needs no answer. The profile turns off
that sender (`com.apple.tccd`) and the one that announces background software
(`com.apple.BTMNotificationAgent`), also for software this repository did not
add. The first one probably also reports an app that macOS blocked, so look in
System Settings > Privacy & Security when an app fails without a reason. macOS
27 obeys the second. Nobody has yet seen here whether it obeys the first:
[a vendor says it cannot be suppressed](https://support.activtrak.com/hc/en-us/articles/56996204379803-macOS-27-Golden-Gate-s-Impact-on-ActivTrak-Deployments).
