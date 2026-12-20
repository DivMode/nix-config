# Local MDM enrollment and privacy permissions

This Mac manages only itself. Review the
[privacy policy](../../modules/darwin/mdm/privacy.nix) before enrolling.
It grants 19 services, including Full Disk Access, Accessibility and access
to personal data, to the signed launch agent parent, the T3 launcher,
T3 Code, Ghostty, Raycast, ChatGPT, its computer-use service, Fluid,
BareDeck and Chrome. Karabiner's core service, LinearMouse and Shottr get
Accessibility only.
All members of `staff` can run jobs under the signed parent. Keep untrusted
accounts out of that group. Only the login user can read the enrollment
identity.

## First enrollment

The first [rebuild](rebuild.md) creates the local keys and the public CSR.
Run the agent commands from the clean, pushed checkout as the login user.
Use the actual download paths in place of the two example paths below.
Each inbox entry must be a regular file with no symlinks in its path.

1. **Owner** — As Account Holder, [request the MDM Vendor CSR Signing Certificate](https://developer.apple.com/contact/).
2. **Owner** — At [Certificates](https://developer.apple.com/account/resources/certificates/add), choose **MDM CSR**, upload `/private/var/lib/nix-mdm-public/mdmcsr.csr` and download `mdm.cer`.
3. **Agent** — Move the certificate into the inbox and rebuild to sign the push request.

   ```sh
   inbox="$HOME/.local/state/nix-mdm/inbox"
   mkdir -p -m 700 "$inbox"
   mv "$HOME/Downloads/mdm.cer" "$inbox/mdm.cer"
   ./scripts/rebuild.sh
   ```

4. **Owner** — At the [Push Certificates Portal](https://identity.apple.com/pushcert/), choose **Create a Certificate**, upload `/private/var/lib/nix-mdm-public/PushCertificateRequest.b64` and download the PEM certificate.
5. **Agent** — Move the downloaded PEM into the inbox and rebuild to prepare enrollment and load the certificate into NanoMDM.

   ```sh
   mv "$HOME/Downloads/downloaded.pem" "$HOME/.local/state/nix-mdm/inbox/push.pem"
   ./scripts/rebuild.sh
   ```

6. **Owner** — Run `open /private/var/lib/nix-mdm-public/enroll.mobileconfig` and approve the downloaded profile in **System Settings → General → Device Management**.

The unsigned enrollment profile contains the local TLS root, the device
PKCS#12 identity and its password, and the MDM settings. Keep it on this
Mac. The owner chose full rights on 2026-12-19. `AccessRights` is `8191`,
granting every right, including device lock, passcode removal and erase.

After enrollment, MDM sends **Local application permissions** separately.
Its five payloads grant TCC permissions, bypass the screen capture alert,
enable notifications for seven apps, approve managed login items and
allow Karabiner's virtual HID system extension.

Agents may run `sfltool` and `profiles` as often as needed, provided the owner
never sees a dialog (owner, 2026-12-19). `sfltool` without root asks for an
administrator password. `profiles install` and `remove`, and opening a
`.mobileconfig`, ask for approval. So the agent command guard allows only read
subcommands, and only as `sudo -n /usr/bin/<tool> <read> ...`:

- `sfltool`: `dumpbtm`, `dump`, `list-info`, `csinfo`
- `profiles`: `show`, `list`, `status`

These reads run as root through the passwordless sudo entry in
`modules/darwin/sudo.nix`. `-n` makes sudo fail instead of prompting.
Claude Code and Codex enforce this through their command hook. Every agent
shell, Antigravity's included, also finds `sfltool`, `profiles` and `open`
stand-ins first on PATH (`ai/shell-guard/bin/agent-privileged`). The allowed form
names the tool by path and never reaches them, so they refuse every
`sfltool` and `profiles` call they see, and opening a `.mobileconfig`.

One gap remains, and only Antigravity has it. Its command hook is not yet
connected to this guard (issue #477), so a call by full path that skips sudo,
such as `/usr/bin/sfltool dumpbtm`, never reaches a stand-in and can still
prompt. No caller in this repository makes that call. authd's log shows that
sfltool asks for `system.privilege.admin` (2026-12-19), the general
administrator right installers also use, so changing that right is not the
fix: it would be the blanket admin change this policy rules out.

A failure of this path is loud, never silent (owner, 2026-12-19). If
`sudo -n` fails, with "a password is required" or any other error, the agent
stops, reports the exact error to its lead and the owner, and never retries
without `-n` or by another route. `scripts/rebuild.sh` checks
`sudo -n /usr/bin/true` before it builds and fails with an error naming
`modules/darwin/sudo.nix`, so a broken entry is caught at the next rebuild.
The repository's own callers, `nix-mdm sync`'s `profiles status` and
`profiles show`, run as root without sudo. A failure exits non-zero and is
logged to `/var/log/nix-mdm-sync.log`. During a rebuild, activation carries on
whatever the sync does and records only a success, with its time.
`scripts/rebuild.sh` finishes its other steps, then exits non-zero with an
error naming that log unless a sync succeeded during this rebuild. Profiles are installed and
removed only by the MDM.

## Delivery and expiry

Activation runs `nix-mdm prepare` before launchd loads the daemons. It
checks the public key of each downloaded certificate against the matching
local private key. It takes the push topic from the certificate UID. After
launchd loads, `nix-mdm sync` uploads a changed push identity and checks
`profiles status -type enrollment`. A signed `mdm.TokenUpdate` webhook
for this Mac's device channel also triggers sync, so initial enrollment
needs no further rebuild.

Sync sends `/private/var/lib/nix-agent/signing/privacy.mobileconfig` with
`InstallProfile`, its PayloadUUID replaced by one derived from the file's
SHA-256. macOS's own installed-profile list (`profiles show`) is the
delivery record: when it shows that UUID and no other version was queued
last, sync does nothing. A version queued last that differs, for example
after a policy is reverted before the Mac checks in, could still replace
the installed one, so sync queues the current version behind it. Otherwise it
queues the profile once per profile version and boot, then requests a
push; a push failure leaves the command queued for the next check-in. An
`Error` for that command, a device checkout, or the first token update of
a new enrollment allows the next activation or token update to queue it
again. Every acknowledgement re-runs sync, so a postponed (`NotNow`) or
superseded command that installs after a newer or reverted policy is
replaced. That correction is limited to one extra copy per profile
version and boot. A root job also runs sync once at each boot, so a
restart queues anything still missing. Without push, a command queued
after the Mac's boot check-in waits for its next check-in. NanoMDM is
patched (`modules/darwin/mdm/nanomdm-queue.patch`) because its queue
otherwise replays an acknowledged command after a `NotNow`, loses
pending commands on a repeated or late report, and can lose a command
enqueued while the device reports or one whose storage failed.

Both Apple certificates expire yearly, and the owner renews them each
year. In the last 30 days every rebuild prints a warning naming the
certificate, its expiry date and the one step that needs the owner's
Apple sign-in. For the vendor certificate, create a new MDM CSR
certificate from `mdmcsr.csr` and save it in the inbox as `mdm.cer`.
For push, choose **Renew** on the existing push certificate with the same
portal account, upload `PushCertificateRequest.b64`, and save the result
in the inbox as `push.pem`. **Create a Certificate** changes the topic
and requires a new enrollment. The vendor certificate only signs the push request: renew it first and
rebuild, which re-signs `PushCertificateRequest.b64`, then renew push
with that request. A rebuild with a new `push.pem` installs it and
uploads it to NanoMDM. An expired vendor certificate does not affect
delivery while push is valid. If push lapses, installed grants stay in
place, and changes wait for the next device check-in, expected at
restart, instead of arriving immediately.

## Services and private files

All listeners bind to `127.0.0.1`. Only the push provider needs outbound
access to `api.push.apple.com`. There is no inbound network listener
on an external interface and no scheduled sync; sync runs on activation,
at boot and on webhook events.

| Port | Service | Function |
| --- | --- | --- |
| 9443 | ghostunnel | Terminates TLS and forwards to 9440. The device uses `https://127.0.0.1:9443/mdm`. |
| 9440 | NanoMDM | Verifies signed MDM requests against the device certificate and protects its API with a random key. |
| 9441 | launchd | Starts a root `nix-mdm webhook` for one connection and verifies the webhook HMAC before acting. |

The root directory `/private/var/lib/nix-mdm` is mode `0700`. A search-only
ACL lets the dedicated service group traverse it. NanoMDM and ghostunnel
run as `_nix-mdm`. Protect these files and directories together.

- Root owns `ca.key`, `device.key`, `password`, `device.p12`, `mdmcsr.key` and
  `push.key`. The temporary API upload body can also contain the push key.
- The service group can read `api-key`, `webhook-key`, `server.key` and the
  server and device certificates. The service owns `data/`, which contains
  NanoMDM's filekv database, push credentials, device tokens and commands.
- In `/private/var/lib/nix-mdm-public`, only the two upload requests are
  public. The enrollment profile contains the device identity and its
  password, so it belongs to the login user, mode `0400`.

The local TLS CA limits names to localhost and 127.0.0.1. Activation renews
the 825-day server certificate when fewer than 60 days remain and then
restarts ghostunnel once to load it.

## Verification and remaining prompts

Check `sudo -n /usr/bin/profiles status -type enrollment` for user-approved
MDM. Check `sudo -n /usr/bin/profiles show -type configuration` for
**Local application permissions** and test
the actual jobs. An enqueue receipt alone does not confirm installation.
The rotated logs are `/var/log/nix-mdm/server.log`,
`/var/log/nix-mdm/tls.log` and `/var/log/nix-mdm-sync.log`. The service
user owns `/var/log/nix-mdm`, because launchd opens a job's log as that
user. Match a reported
`Error` to the command UUID in the sync log. Activation also reports sync
failures on stderr. Preparation failures stop activation.

The TCC payload can only deny camera and microphone access. Screen
recording and input monitoring still need interactive approval. Bypassing
the screen capture alert does not grant recording permission.
Automation grants need a specific receiving application. Playwright's
ad-hoc signed headless browser has no stable requirement or protected
installation path. Test any of these workflows before remote operation.
