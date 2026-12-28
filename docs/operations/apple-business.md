# Apple Business delivery

For owner instructions, see [Set up a Mac](../setup/abm.md#set-up-a-mac).
Apple Business sends apps, permissions and settings to a list of recipients
called a **Blueprint**. The owner selects the travel Mac or authorizes an
agent to select that specific Mac. Two manual OpenTofu commands
on the Studio maintain the settings in separate local state. Neither
command chooses travel Macs. No machine identifier goes in the host configuration.

## Register the company

1. Choose **Get Started** at [Apple Business](https://business.apple.com/).
   Have the company's legal name, address, country or region, time zone,
   phone number and website ready. The [sign-up form](https://support.apple.com/guide/business/axm402206497/web)
   lists the website as optional.
2. For the [first Organization Administrator](https://support.apple.com/guide/business/requirements-axm6d9dc7acf/web),
   use your legal first and last name, work phone and a work email address
   never used for an Apple Account. Enter the email and phone codes and
   accept the terms.
3. In **Settings → Organization → Verify Now**, use
   [two verification methods](https://support.apple.com/guide/business/axm402206497/web).
   Use the company's existing D-U-N-S number for **Business ID** (Apple also
   accepts an EIN). Then add a DNS TXT record, select the company's app in
   App Store Connect or upload an official document such as a business license.
   Select **Send for Review**.

Apple must approve the company within **60 days of sign-up**. Review can take
up to five business days, longer at busy times.

## Studio enrollment

1. In the signed-in Apple Business session, select **Devices → Management
   Services → Device Enrollment → Mac → Enroll as an organization-owned
   device**. The Mac must support [account-driven device enrollment](https://support.apple.com/guide/business/axma9a72e8a5/web)
   (macOS 14.1 or later).
2. Review the Studio plan and apply it once. It requires one active internal
   administrator with a work account. The Studio list has one user, no
   groups or devices, no apps or packages and just the locally generated
   permissions profile. Unexpected existing recipients stop the plan.
3. On the Studio, use **System Settings → General → Device Management →
   Sign In to Work or School Account**. Personal iCloud stays available.
   Apple Business (the MDM) sends the Studio privacy profile.
   Verify enrollment with `sudo -n /usr/bin/profiles status -type enrollment`
   and installed settings with `sudo -n /usr/bin/profiles show -type configuration`.
   Keep the output private. Verify the actual [permissions](mdm.md) on the Mac.

Apple [associates user settings with that user's devices](https://support.apple.com/guide/business/axm0d43737a4/web).
The travel Mac has no work sign-in. Its list contains only devices, with empty
user and group sets. The Studio never receives the travel credentials,
network policy or software through its account. Adding a work sign-in on
the travel Mac later could make it eligible for the Studio settings too. Apple's
[privacy payload](https://support.apple.com/guide/deployment/dep38df53c2a/web)
requires device delivery. The enrollment table confirms Mac supervision,
but does not prove installation of this particular payload. Check both Macs.

## Host and API setup

Set the following in the Studio's ignored `local.nix` using the
[template](../../local.example.nix). Use item references without a field
suffix except for the two Access field references. Keep all credential
values out of Nix. An absent or null API reference disables both commands.
The first row enables the Studio command. The remaining rows prepare the travel Mac.

| Setting | Required value or Connect item fields |
| --- | --- |
| `onePassword.appleBusinessApiReference` | `client_id`, `key_id`, `private_key` |
| `onePassword.installerSigningReference` | `certificate` (the Developer ID Installer certificate) and `private_key` (its unencrypted PKCS#8 key), each in PEM format, for signing only. The signer checks that they match |
| `onePassword.travelBootstrapReference` | `ConnectHost` (the unchanged `onePassword.connectHost`), `VaultID` and `ItemID` for the travel Mac token item |
| `onePassword.connectFallbackHost` | HTTPS origin of the Connect replica behind Cloudflare Access |
| `onePassword.connectFallbackClientIdReference` | Full Connect field reference for the Access client ID |
| `onePassword.connectFallbackClientSecretReference` | Full Connect field reference for the Access client secret |
| `onePassword.travelWarpReference` | `organization`, `auth_client_id`, `auth_client_secret` for device enrollment |
| `onePassword.travelLauncherReference` | The travel Mac’s preissued launcher `certificate` and `private_key` in PEM format |
| `appleBusiness.bootstrapUrl` | Anonymous HTTPS URL of the signed release asset. Set together with the digest |
| `appleBusiness.bootstrapRepository` | HTTPS clone URL the travel Mac reads from its managed enrollment settings. The signed package names no repository |
| `appleBusiness.bootstrapSha256` | SHA-256 printed when signing the versioned bootstrap package. With the API reference set, this enables the travel command. |

The Studio's existing Connect identity needs read access to the travel
token item. The command rejects the Studio's own item before fetching
the travel token. It verifies that the stored Studio token matches the
active one. It compares the active token ID from that same check with the
ID in the exact travel credential it will deliver. A match or a missing
identity stops the operation. The Studio token stays in the Connect loader.
It refuses to edit a privacy profile shared with another
settings list. The travel token needs read access to that dedicated item,
the launcher, configuration and runtime items, and read/write access to
the backup note. The manual command validates the two item identifiers
and reads `access-token` directly through its Connect field reader. On
the travel Mac that same token authorizes the first read of its own item
through the HTTPS fallback. This verifies access before the first switch.
No new token is issued during a reset or when adding another Mac.

The Studio checks that `ConnectHost` matches `onePassword.connectHost`,
uses only the declared HTTPS fallback origin and reads both Access fields
at command time. The travel Mac needs read access to those fields for
subsequent refreshes.

**Ongoing exposure.** Apple Business (the MDM) sends these settings to list
members and retains them for future enrollments. All travel Macs share the same Connect token, Access
credentials and WARP enrollment credentials. Local processes on those
Macs and anyone able to inspect the Apple Business payload can read them
for as long as the settings remain installed. The installer works from a
root-only copy. This does not protect Apple's original. Someone who copies
the credentials may retain access after profile removal. See [loss or
theft](#loss-or-theft). Separate credentials per Mac are a future change.
Keep settings, logs and state private.

On the Studio, run `nix-config-issue-travel-launcher VAULT TITLE` once
using the vault and new item title from `onePassword.travelLauncherReference`.
[install-agent](../../modules/darwin/agent-launcher/src/bin/install-agent.rs)
generates the travel Mac's separate launcher key pair and stores it through Connect
from a temporary 0600 file. A matching title blocks reissuance. The Studio
uses the certificate for the privacy policy. The travel Mac verifies the key pair
on installation and rejects a different certificate on later activations.
The travel privacy profile carries the launcher's signing requirement in
a managed preference alongside the grants. It includes `ExpectedLogin`,
the account name in `local.nix` (`user`). Setup waits for that profile.
Before any unattended launch, activation checks the certificate selected
by the restored Mac configuration against the delivered requirement.
Verify the permissions on the enrolled Mac separately.

The Studio backup must include the launcher reference and use the same
account path. When deriving a travel note, setup replaces the Studio's
`onePassword.connectReference` with `op://<VaultID>/<ItemID>/access-token`
from enrollment. A restored note must already match. Setup checks those
references and evaluates the host before saving or installing a note.

Only the manual command reads Apple API credentials through Connect.
Only the OpenTofu command and its provider receive those values in their
environment, with scope
`business.api`. See [provider authentication](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/internal/provider/provider.go#L54-L58).
The [Nix build](../../modules/darwin/apple-business/provider.nix) disables
all reads and writes of axm's [OAuth disk cache](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/internal/client/client_oauth.go#L338-L478).
OAuth assertions and API tokens stay in memory. Each run gets a fresh mode-0700
temporary directory for OpenTofu metadata, removed on exit unless it holds
unsaved state.

## One-time preparation by an agent

Prepare the contents ahead of time. The signed-in Apple Business session
is required for registration and the web controls below. Start with the
`nix-config device management` role. Enable only the permission for device
management service assignment and defaults. Stop if Apple also requires
device deletion or release, service removal, account or role edits, password
resets or federation. Verify the effective permissions. Keep the existing
default for new Macs.

### Signing and portal registration

Build from the public checkout on macOS with Apple's Command Line Tools.
Merge the release before publishing it: the package runs `main`'s
`scripts/bootstrap.sh`, which must already accept what the package passes.

Set `NIX_CONFIG_LOCAL` to the absolute path of the Studio's ignored file
for the real signature. The self-test uses a temporary disposable key,
disables timestamping and checks for the expected untrusted signer.

```sh
membrake exec --label "nix-config: unsigned package" -- nix build --no-link --print-out-paths .#travel-bootstrap
membrake exec --label "nix-config: signature test" -- nix run .#sign-travel-bootstrap -- --self-test
membrake exec --label "nix-config: sign package" -- nix run --impure .#sign-travel-bootstrap -- nix-config-bootstrap-1.1.7.pkg
```

The builder wraps the scripts in a product archive. In the first macOS 15
deployment, the Mac downloaded the signed component and stopped with
`Could not create PKProduct` because `Distribution` was missing. Before
signing, the build checks that this file references the versioned component
and verifies its scripts. Verify delivery from the Mac's installer log
and the setup job after publishing. A download alone does not run setup.

The signer uses nixpkgs `rcodesign`, Connect and a private temporary
directory. It first signs the setup launcher with the travel identity in
`onePassword.travelLauncherReference`, which the travel profile names, then
the package with `onePassword.installerSigningReference`. It prints the
signed package's SHA-256 and checks the signature with `pkgutil`. It has no
upload step. Verify Developer ID Installer trust
before publishing. Attach **only the signed package** to a versioned public
release outside this repository: the signature names the signing
organization, which this public repository must not. Keep each URL immutable
and anonymously downloadable, and set it in `appleBusiness.bootstrapUrl`.
Bump [the version](../../bootstrap/metadata.nix) for a new asset.

The API lists packages. In the signed-in session, use
[**Devices → macOS Packages**](https://support.apple.com/guide/business/axm8e397e77d/web)
to check the current package. Reuse a matching entry. Register only a
missing version from this table and select **Save**. Never recreate an
older installer.

For every package update, keep the current registration until Apple shows
the replacement on the intended list. Verify the new entry and a clean
plan, then check every list for the old package. Once it has no assignments,
delete the old registration in **Devices → macOS Packages** and verify it
is gone. Keep the stored installers for recovery. Never remove a device
or change its management service as part of a package update.

| Name | URL | SHA-256 | Bundle ID |
| --- | --- | --- | --- |
| `nix-config bootstrap 1.1.7` | `appleBusiness.bootstrapUrl` | `appleBusiness.bootstrapSha256` | `org.nix-config.bootstrap` |

This package carries its own setup window. swiftDialog, which drew it up to
1.1.3, is no longer on the list.

Use the package **receipt identifier** `org.nix-config.bootstrap` for the
bootstrap bundle ID. Apple does not track the window's app. Set the signed
digest in `appleBusiness.bootstrapSha256`. The plan uses a single
`axm_packages` inventory and checks each unique name, URL, SHA-256 and
bundle ID set against [the release metadata](../../bootstrap/metadata.nix)
and the two local settings.
The protected log names missing, ambiguous or mismatched packages.

In **Devices → Managed Apps → Xcode → Configuration**, choose automatic
installation when assigned to a user and save. [Apple describes this setting](https://support.apple.com/guide/business/axmf6ab5d3eb/web)
for users. The travel list contains only devices, so verify the download
on the Mac. The provider can attach a licensed app but cannot set this
switch. Keep the existing Xcode license.

FileVault comes from [Apple's own configuration](https://support.apple.com/guide/business/axm1dd824baf/web),
because that one stores the Mac's recovery key in Apple Business. Set it up once
on the website, before the Mac is erased:

1. Upload a certificate in **Devices → Management Services → Built-in device
   management**: PEM format, with an RSA key of at least 2048 bits. Without it
   Apple does not apply the configuration, even when it is on the list. Keep its
   private key in 1Password: Apple Business shows an administrator only the
   encrypted recovery key, and nothing else opens it.
2. Create the configuration with the exact name `nix-config FileVault`. The next
   `apply` adds it to the travel list, and one after a rename takes it off.

Apple does not say when this configuration turns FileVault on.
[Elsewhere](https://support.apple.com/guide/deployment/dep0a2cb7686/web) it names
Setup Assistant and the next login.

Xcode comes through Apps and Books, which licenses even free apps only after
the organization's [tax status](https://support.apple.com/guide/business/axmb43b66449/web)
is approved (**Settings → Organization → Apps and Books → Edit**). The plan
looks up Xcode in `axm_apps`. Two matches stop the plan. With none, a
manual `plan` warns. A license alone cannot deliver Xcode to an unassigned
Mac. The travel host uses Command Line Tools until Xcode arrives.

Keep Cloudflare One out of Apple's package list for this Mac. Apple can
start the app before the settings arrive. Unattended setup installs the
[pinned Cloudflare package](../../bootstrap/metadata.nix) after checking its
managed settings. Cloudflare's [first-launch demonstration](https://cloudflare.tv/shows/agents-week/cloudflare-mesh-secure-private-networking/jvP4byOv)
shows the personal browsing and organization choices. A managed Mac should
register with the organization automatically. The
[`onboarding` option](https://developers.cloudflare.com/cloudflare-one/team-and-resources/devices/cloudflare-one-client/deployment/mdm-deployment/parameters/#onboarding)
only controls privacy screens.

The WARP client
uses the [managed deployment](https://developers.cloudflare.com/cloudflare-one/team-and-resources/devices/cloudflare-one-client/deployment/mdm-deployment/)
settings in `com.cloudflare.warp`. The default daemon tunnel reaches Connect
through private routing. Configure the route and enrollment policy before
the wipe. The same travel setting enables Cloudflare One alerts alongside
the other apps and approves the background services by signing team
for both `com.cloudflare.1dot1dot1dot1.macos.warp.daemon` and
`com.cloudflare.warp.updater`.

## Rebuild

Before the first setup, verify the built-in Apple Business service is the
default for new Macs, the travel token can read its own item, the network
policy is ready, the Apple-delivered installer and the pinned Cloudflare
download are available and verified, Xcode
is licensed and a clean build is installed. Use `./scripts/rebuild.sh`.
A rebuild installs the commands without running them. Check registered
packages against the signed release during the first web session. No
operation here writes the default or releases a Mac.

### Supported hardware

The travel list supports one Apple silicon Mac mini and one Apple silicon MacBook.
Setup stops on an unknown model so it cannot claim the mini's backup.
Apple [confirmed at WWDC25](https://developer.apple.com/videos/play/wwdc2025/102/)
that macOS Tahoe 26 was the final Intel release. [macOS 27](https://support.apple.com/127255)
requires Apple silicon, and so does the pinned Nixpkgs 26.11, which
[dropped Intel Macs](https://nixos.org/blog/announcements/2026/nixos-2611/).
The travel configuration and progress utility target Apple silicon.

The installer checks for an existing system and verifies the processor
before installing anything or reading setup preferences. A skipped
installation records a non-secret
reason in the installer log and the private setup log. **Setup Your Mac**
shows it if a console session exists. Apple Business (the MDM) sends credentials
and WARP settings independently even in these cases. A skip stops the installer only.
Confirm the list still contains only intended Macs.

### Preparing the list once

After package registration, review the [travel plan](#manual-operations).
Stage the single `nix-config travel-mac` configuration with the authorized
travel apply. It carries the setup keys and WARP credentials even before
the first list exists. Verify the profile contents privately, check that
no other list uses it and confirm that no recipient or default changes.
The next plan should have no changes.

In the same signed-in session open
[Devices → Blueprints](https://support.apple.com/guide/business/axm0d43737a4/web).
On a phone the [menu is at the top left](https://support.apple.com/guide/business/aside/axm44a94a33e/1/web/1).
If the list is missing, choose **Add → Custom Blueprint → Continue**.
Name it `nix-config travel-mac` and leave **People** empty. Select only
the setting of that exact name, the current package in the table
and Xcode. Leave all older settings and installers unselected.

The first list needs a recipient before it can be saved. Without an
authorized Mac, leave the draft unsaved. Never use a temporary recipient,
**All Users** or a work account to make the form save. A user assignment
can send the travel keys and permissions to other Macs.

### Check the Mac before continuing setup

Use the owner's signed-in regular browser. Check the organization and
account first. Only act on the specific Mac the owner authorized. Keep
device identifiers, account details and keys out of chat, logs and Git.
Leave the Studio, default assignment and all unrelated records alone.

1. After [Configurator](https://support.apple.com/guide/business/axm200a54d59/web)
   says **Mac Added**, find the Mac in **Devices → Inventory**. On the
   first enrollment, **Devices Added by Apple Configurator 2** held the
   Mac while **Built-in device management** had zero Macs, even though
   the default for Macs was correct. **Add devices** was disabled. The
   inventory did not show which option was used on the phone.
2. If that same Mac is still in the Configurator holding list, use **Assign
   Device Management → Built-in device management → Continue → Confirm**.
   Check that the activity completed and reopen the device to verify the
   service. The first Mac became selectable after that move. If it already
   has the right service, skip the move. Stop on an ambiguous match or any
   different active service. Never release a device.
3. Under **Devices → Blueprints**, check the saved list before creating
   anything. The first list was saved as **Custom Blueprint** with **All
   Users**. The plan correctly refused to share the travel setting with
   another list. Verify the exact contents and ownership before repairing
   the existing list. Remove the unintended group under **People → Edit
   user groups → Save → Save new changes**. Confirm zero users and groups,
   then use **Edit name** to restore the exact name. Never create a
   duplicate or delete the original to resolve a name mismatch.
4. Under **Devices → Add devices**, select just the authorized Mac.
   Select **Add → Save new changes** on an existing list or **Create
   Blueprint** for a new one. Reopen it and verify the exact devices, no
   people, one travel setting and two apps (the installer and Xcode).
   Leave automatic approval unchanged. Only the owner can change **Approve
   recently added devices for management without manual review**. It may
   already be selected. If review is required, the owner checks the
   enrollment details and certificate fingerprint in **Devices → Inventory**
   before approving. See [Apple's enrollment rules](https://support.apple.com/guide/business/axma9a72e8a5/web).
5. After restart, verify **Managed** and **Automated Device Enrollment**
   (Apple recognized the Mac during setup). **User → Unassigned** is
   expected for a device-only list. The normal local login is independent.
   [Configurator's 30-day release period](https://support.apple.com/guide/business/axm200a54d59/web)
   starts at assignment and successful enrollment.

No Studio sync is needed for these steps. At maintenance time the first
[travel plan](#manual-operations) should import the existing list by exact
name with zero adds, changes or destroys. After the authorized import,
verify a second plan has no changes. OpenTofu ignores travel device changes,
including removals. It rejects users, groups and direct overlap with the
Studio list. Those checks run at sync time, after a mistaken selection
could already have delivered settings. They cannot detect indirect
membership through a work account.

### Check delivery after login

**Managed** confirms enrollment. A clean plan confirms the saved configuration.
Neither proves that a package ran. In the first setup, the Mac reported the
configuration installed while two packages still showed **Installing** and
the setup package had no status row.

- `nix-config-apple-business status` shows without the website when each Mac
  enrolled and last checked in, its list, whether Apple recorded the installer
  and Xcode for it, and Apple's own log of the last day. It changes nothing.
- **After a reset**, Apple can hold the Mac until someone approves it, and
  until then sends it nothing: no settings, installer or Xcode. The Mac shows
  **Pending Approval** in **Devices → Inventory**, and `status` ends with
  `NOT_FOUND` for it. On 2026-12-22 the travel Mac was erased on the Mac itself
  and stopped like this for 42 minutes, until the owner clicked **Approve**.
  Then it fetched the installer at once. Taking the installer and Xcode off the
  list and adding them again had changed nothing.
- The next reset, on 2026-12-23, needed no approval. The owner clicked
  **Enroll** on the Mac at 08:23 HST, and the website showed the Mac only then.
  Settings and installer arrived during Apple's own screens. The likely reason,
  a guess, is that Apple kept the approval of the day before.
- So a reset can need approval, and when is not known. [Apple's
  guide](https://support.apple.com/guide/business/axma9a72e8a5/web) says that a Mac
  "with a device subscription" needs approval, without explaining the term, and
  skips it only for one that was "never previously" approved and managed. In [the one
  published test](https://github.com/hitoshiichikawa/apple-business-go/blob/main/docs/specs/68-api-2-9-mdm-commands/impl-notes.md)
  an iPhone erased three times by Apple's command was held after the first
  erase only. The API shows no pending approval and cannot approve.
- In **Inventory**, check **Last Seen**, **Apps** and **Configurations** on
  the same Mac. Verify **Configurations → nix-config travel-mac → Install
  Status** separately. Check **macOS Packages → each installer → Install
  Status** for that Mac and the last update time. Check Xcode under
  **Managed Apps**. [Apple queues packages](https://support.apple.com/guide/business/axmeeed343b0/web)
  independently and gives no delivery deadline.
- [Apple tracks application bundle IDs](https://support.apple.com/guide/business/axmeeed343b0/web).
  The installer leaves a receipt (`pkgutil --pkg-info org.nix-config.bootstrap`)
  and no app that Apple tracks.
  An empty report cannot establish whether it ran. Check the registered
  downloads, hashes and signatures without exposing the URLs. Never
  broaden the recipients or remove the configuration to retry delivery.
- On the Mac, the setup installer stages `/Library/Management/nix-config/bootstrap.sh`
  and `/Library/LaunchDaemons/org.nix-config.bootstrap.plist`, and the window
  as `/Library/Management/nix-config/Setup Your Mac.app`. Check the
  installer log and the private setup log locally if needed. Never publish
  raw logs or managed preferences. Keep the first administrator logged in
  and online. A Cloudflare prompt alone proves neither setup nor connectivity.
- Check the actual files in `/Library/Managed Preferences` without printing
  their values. On macOS 15.7.7, the installed profile contained all three
  domains in a single preferences payload, but only the launcher file existed.
  After one payload per domain arrived in the same profile, the setup and
  Cloudflare files appeared and the client connected automatically. Verify
  the managed registration and tunnel separately from the app's presence.
- For the first-launch choice, compare the installer's `Opening Cloudflare
  WARP app` event with the client's configuration lookup. On the first Mac,
  the client launched in Setup Assistant before account creation and reported
  `available_configs=[]`. It exited at account creation without a selection.
  Once the profile arrived, the client reported managed mode, onboarding
  off and a connected tunnel. Verify this sequence again on a fresh install.

## Completion

The travel profile keeps the Mac awake from enrollment. The
[power settings](../../modules/darwin/power.nix) apply only after the first
activation, and macOS sleeps after one minute by default. macOS refuses the
Nix installer's edit of `/etc/fstab` unless the program `launchd` started has
file access. The setup job therefore starts through a signed launcher, and the
profile gives it the [same 19 permissions](mdm.md) as the resident one.

Apple Business (the MDM) sends the installer and settings
independently. The installer starts on delivery, usually while somebody is still
on Apple's first screens, and checks for setup and privacy
settings every second. Out-of-order delivery keeps the same attempt running.

Setup has two parts:

1. **The Mac's**, as root, without waiting for an account: Apple's command line
   tools, the Data volume, this repository, Nix, `local.nix`, and the finished
   system in the Nix store (`setup-mac.sh --before-login`). It is made for the
   account in `ExpectedLogin`, but creates nothing in a home folder.
2. **The person's**, once the first administrator is at the desktop and Apple's
   screens are gone: Cloudflare, the first activation with apps and settings, and
   the final rebuild (`setup-mac.sh --unattended`).

The first part reads 1Password through the HTTPS fallback, which needs only the
keys Apple sent. Cloudflare's app comes later because it needs somebody at the
desktop, and nothing before it needs the home network.

Most of the time is downloads. On 2026-12-23 one home connection gave GitHub
0.05 MB/s while other sites got 2 to 5 MB/s, and steps that had taken seconds the
night before took minutes.

The window opens at that login and shows what was already done. After a minute of
waiting for settings it suggests checking list membership. The local
administrator and window use the same console session. Personal iCloud is
optional. If the account name differs from `ExpectedLogin`, a local alert
shows the correction and the private `wrong-login` marker stops retries
before the second part. If the session is unavailable,
only the message is retried for the original login. It stays until
acknowledged. That clears the names from the marker and leaves setup
stopped. Other failures are retried every 30 seconds. The setup
job unloads after success.
A retry
can resume an activated system only when the installed generation carries
the unattended marker and the private setup state matches. A manual switch
omits that marker and stops retries.

Each attempt starts in the installed `bootstrap.sh`, which downloads `main`'s
as `bootstrap-main.sh` and restarts in it, so a merged fix to it or to
`setup-mac.sh` reaches the Mac on its next attempt (GitHub caches the file for
five minutes). The [setup window's page](#the-setup-window) comes along.
Offline, the installed copy continues. Only the installer's own files need a
new package: the `postinstall` script, the launcher, the window's app and its
reader, the two `launchd` jobs and what `bootstrap.sh` does before that
download. A run in progress keeps the commit it started with when `main` moves.

The
[multi-user Nix installer](https://nix.dev/manual/nix/2.19/installation/installing-binary)
runs as root, and again after an attempt that ended before it finished. A validated temporary sudoers rule for the first administrator's UID expires
after four hours even if a power failure prevents cleanup. The daemon
removes it on exit. Each attempt checks the APFS container, mount point
and volume UUID, then checks that the Nix daemon answers.
If the installed daemon is unloaded, setup loads its existing plist once
and checks the store again. An unmounted store, missing plist or unresponsive
loaded daemon stops the attempt for repair. The daemon reads the
`org.nix-config.bootstrap` settings and uses macOS curl to fetch the travel Mac's
token through Access over verified HTTPS without redirects. A private
0600 header file holds the bearer and both Access headers. Setup verifies
the returned vault and item IDs. The returned `access-token` must match
the credential delivered by Apple before setup can cache it. A root-written
0600 file on stdin supplies both parts. The person's validates and
atomically publishes the token and fallback cache before the first activation.
Each attempt prefers the latest settings from Apple so a corrected grant
can replace an expired one. The private copy covers a missing settings file
and is removed after successful setup.

The travel Mac keeps the same Connect primary address as the Studio. Because a
[travel network can overlap a private route](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/private-net/cloudflared/connect-cidr/#router-configuration),
setup and Home Manager set `OP_CONNECT_PRIMARY_TUNNEL_ONLY=1` so the reader
binds the primary socket to a `utun` interface before connecting. If traffic
would route locally, for example while WARP is down, the reader uses the
cached HTTPS Access fallback or fails closed. At home the travel Mac's LAN is a
different range from the routed private network, so WARP normally carries the
primary there too. The work monorepo's SST provider reads `OP_CONNECT_HOST`
directly and is outside this repository.
**Run deploys from the travel Mac only while WARP is connected.**

Check `/var/log/nix-config-bootstrap.log` (readable by administrators) and
`/private/var/db/nix-config-bootstrap/done`. Verify the activated host is
`travel-mac`, the travel profile is present, the network client is
connected and the privacy settings match the travel Mac’s launcher certificate. The marker
prevents a second bootstrap. Connect enrollment uses the HTTPS fallback. The
window's Cloudflare row reports only that the app was installed. Verify the
tunnel separately. Setup never waits for Xcode. A job in
[`xcode.nix`](../../modules/darwin/xcode.nix) completes the license, the
simulator and the Metal Toolchain beside it, as soon as Apple has sent Xcode,
and again after each Xcode update. It repeats every few minutes until nothing is
missing. Its log is `/var/log/nix-config-xcode.log`.

Nothing can reach the Mac before setup is done. So once it can use 1Password,
setup saves the end of its log there as **nix-config setup log (travel-mac)**
on the mini or **nix-config setup log (travel-macbook)** on the laptop.
It does this when it starts to build, before the final rebuild, and when a
try ends or fails.
Read it on the Studio, in the vault that holds the travel Mac's `local.nix`:

```sh
nix-config-connect-note get <vault> 'nix-config setup log (travel-mac)' <new file>
```

A try that fails before 1Password works sends nothing. Its lines come with the
next try that gets further.

### The setup window

`/Library/LaunchDaemons/org.nix-config.bootstrap.progress.plist` runs a reader
as root. It turns the setup log into plain lines and sends them to **Setup Your
Mac**, an app that runs as the person at the Mac, through a pipe. The text is
never in a file that others could read. Setup waits for neither program.

The reader opens with the login, so it reads the log from its beginning. Setup
therefore writes the time into the log (`@setup at`): with each step, and every
second before the login. The total is the sum of the steps. The hours a Mac
waited for its account count for nothing (`@setup paused`).

- Until setup is done, the window fills the screen and uses macOS's own kiosk
  options, so nobody can quit it, switch apps or log out. It lies above
  the Dock, but below any question of macOS until that is answered.
- **Set up in the background** is there all the time and frees the Mac. Silence
  or a failure never does: a long build is as quiet as a setup that hangs. The
  reader keeps the choice in `/private/var/db/nix-config-bootstrap/taken`, so it
  holds for the rest of setup.
- After that button, and when the reader is gone, the Mac is free and the window
  an ordinary one that can be closed and opened again from the Dock. A window
  that hangs ends itself.
- When setup is done, the window keeps the screen but holds nothing any more. It
  says **Your Mac is ready** and what is left to do, so that nobody who walked
  away misses it. **Start using your Mac** fades it out.
  On the travel Mac what is left then opens by itself, one after another: the
  settings page for Shottr, FluidVoice and Raycast's restore page
  ([new-mac.nix](../../modules/home/new-mac.nix)).
- The reader opens a window that ended early again within a few seconds.
- After three failures in a row at one step the window says **Setup can't fix
  this by itself**, with the reason and the last lines. Setup keeps trying.
- A download that stops moving counts as no change, even while its tool keeps
  redrawing a clock.

Everything the window shows and says is in
[one page](../../bootstrap/progress/src/bin/setup-window/page.html): layout,
colours, icons, step names and sentences. Merge a change to it and the next
attempt fetches it as `/Library/Management/nix-config/setup-window.html`, beside
the signed app. The window then opens again with it. The app shows the copy built
into it when there is no such file, when the file is cut short or has another
`setup-view` number, and after a window with it broke.

That number is the version of the reader's message. A message with something new
for the page, or a change of the lines made from the log, of the steps or of the
lock, needs a new package.

### The list beside the apps

**Start using your Mac** also opens a small window with what is left, before the
first app asks for something. **Open** beside an item opens the place where it is
done. The window then goes beside that app, follows it, and shows the steps until the
Mac confirms that the item is done. ChatGPT's computer use asks for its permissions
in the same way. For the first three, which open by themselves, the steps come by
themselves too. It stays above the apps without taking the keyboard, and closes
after the last tick or with its Close button. It is a [program of its
own](../../bootstrap/progress/src/bin/setup-checklist/main.rs), which the
configuration starts as the job `setup-checklist`. The setup window is signed ad
hoc and may read none of the places below. The job may, through the [agent
launcher](../../modules/darwin/agent-launcher.nix), and a change to it needs no new
package.

A tick needs a sign that exists only once the thing is done
([checks.rs](../../bootstrap/progress/src/bin/setup-checklist/checks.rs)):

| Item | Sign |
| --- | --- |
| Shottr | Screen recording in macOS's list of permissions |
| Computer Use | Screen recording for `com.openai.sky.CUAService`, ChatGPT's plug-in `computer-use` (**Any App**) in its configuration, and what OpenAI's installer says about **Locked use**. Open reveals the helper via the link in `~/Applications` or the installed copy in `~/.codex/computer-use`, then opens Screen Recording. macOS requires a person to grant it. If that is done and one of the other two is off, Open leads to ChatGPT's settings. |
| FluidVoice | The answer about the microphone in macOS's log, since the list with it is closed even to root |
| Raycast | Its log says that it imported the backup, with a count for every part and no error |
| 1Password | It has an account. Nothing in it is read |
| T3 Code | It saved a connection, its window has talked to the Studio's address, and an account was linked in this setup. None of them says that local networks are allowed, so that stays a reminder |
| Claude, ChatGPT | Their own command says that they are signed in, for ChatGPT with an account and not a key |
| Apple Account | macOS's own notes that an account is signed in and that Find My Mac is on |
| Chrome | A profile with a Google account |
| Settings | What [passwords.nix](../../modules/home/passwords.nix) sets, read back |

Most of these are undocumented, so an update can take one away. A check that fails,
hangs or finds neither answer turns its item into a plain reminder, **This Mac can't
check it**, and holds up nothing else. `~/Library/Logs/setup-checklist.log` has every
answer of the checks. Look for the new sign on a Mac where the thing is done.

## Loss or theft

Act immediately from the remote agent. Never [release a device](https://support.apple.com/guide/business/release-devices-axmec4d28461/web)
or erase it. Keep the missing Mac off the travel list, even if it enrolls again.

**Assume an erased Mac can enroll again.** Apple [disallows Activation
Lock by default on supervised Macs](https://support.apple.com/guide/security/sec0f8dfd030/web).
A management service can send [a Settings command](https://github.com/apple/device-management/blob/release/mdm/commands/settings.yaml#L693-L704)
with `MDMOptions.ActivationLockAllowedWhileSupervised`. This is a command,
not a [restriction a profile can apply](https://github.com/apple/device-management/blob/release/mdm/profiles/com.apple.applicationaccess.yaml).
Apple Business documents [turning the lock off](https://support.apple.com/guide/business/axm812df1dd8/web)
and [reading its status](https://developer.apple.com/documentation/applebusinessapi/get-the-activation-lock-status-information-for-an-orgdevice).
There is no documented control to enable it through the built-in service.
Personal Find My alone is insufficient evidence. Between theft and removal
from the settings list, a thief could erase the Mac, enroll it again and
receive the shared keys.

1. Identify only the reported Mac from the existing inventory and verify
   its current membership. Through the approved Apple Business credentials,
   [request a remote lock](https://developer.apple.com/documentation/applebusinessapi/create-a-mdmcommandexecution)
   with `POST /v1/mdmCommandExecutions`, `DEVICE_LOCK` and channel `DEVICE`.
   Keep the returned status private. An offline Mac cannot receive it yet.
2. Immediately [remove that device from the travel list](https://developer.apple.com/documentation/applebusinessapi/remove-org-devices-from-a-blueprint)
   using `DELETE /v1/blueprints/{id}/relationships/orgDevices` with only its
   inventory reference in the request body. Preserve the list, other members,
   management service and organization ownership. Read back membership.
   If Apple refuses the last removal, treat enrollment as still possible.
3. Independently of lock delivery and removal, use the network repository's
   declared Connect-backed loader and Cloudflare API to revoke the shared
   WARP enrollment token and [revoke existing registrations](https://developers.cloudflare.com/api/zero-trust/devices/methods/revoke/)
   for the missing Mac. [Delete the Access service token](https://developers.cloudflare.com/cloudflare-one/access-controls/service-credentials/service-tokens/)
   protecting the HTTPS fallback and invalidate associated sessions. Prevent
   the owning configuration from recreating either token. Check that both
   routes to Connect are closed. Shared credentials mean other travel Macs
   and fallback consumers can lose access too.
4. Never distribute replacements while the missing device can receive
   them. Once both remote routes are confirmed closed, deleting the
   shared Connect token can wait until the owner returns home. This
   containment assumes no other route to Connect. It cannot undo earlier
   access or recover secrets already copied.

## Manual operations

Use only the pair for the intended target. Run each command separately.
Keep plan details private. Do not apply a surprise removal or a change
to an existing recipient.

```sh
sudo -n /run/current-system/sw/bin/nix-config-apple-business-studio plan
sudo -n /run/current-system/sw/bin/nix-config-apple-business-studio apply
```

```sh
sudo -n /run/current-system/sw/bin/nix-config-apple-business status
sudo -n /run/current-system/sw/bin/nix-config-apple-business plan
sudo -n /run/current-system/sw/bin/nix-config-apple-business apply
```

For [manual recovery](../setup/new-mac.md#travel-mac), the travel host's
dedicated APFS volume named `Data` must be mounted. Its checkout lives at
`/Volumes/Data/Developer/nix-config`.

## Recovery and upgrades

State lives in `/private/var/lib/nix-apple-business-studio` and
`/private/var/lib/nix-apple-business`. Treat both as credentials.
After an ambiguous creation or lost state, review a fresh plan. Unique
names allow automatic import. Duplicates require reconciliation before
applying. Never destroy a remote object to repair local state.

On upgrade, back up state privately and verify that the current profile
and package registrations can be recovered. Expect an in-place update to
`nix-config travel-mac`. OpenTofu forgets the old `axm_configuration.travel`
entries, including any separate notifications entry, without deleting
anything in Apple Business. The Mac default stays unchanged. Stop on a
planned deletion, replacement or recipient change.

After applying, read back the full profile privately. Verify the launcher
requirement and login, permissions, notifications, background services,
setup and WARP preferences. Check the list, if present, for that single
setting, the current package, Xcode and unchanged recipients.
Confirm a clean plan. Follow the [package update procedure](#signing-and-portal-registration)
on each release. Retirement of the original separate settings is a one-time operation.
Only after verifying ownership, recoverability and zero assignments across
all lists may an authorized operator retire the obsolete bootstrap, WARP,
services and notifications settings.
Leave any shared or uncertain record alone.

### Failed state write

If [OpenTofu cannot save an apply](https://github.com/opentofu/opentofu/blob/v1.11.14/internal/backend/local/backend_apply.go#L331-L365),
the runner preserves any `errored.tfstate` and writes any emergency JSON
from stderr to `emergency.tfstate` in the failed channel's state directory.
Both are root-only 0600 files and either blocks that channel's command.
The log contains redacted diagnostics.
Fix the storage problem and back up the state directory privately.

Prefer the complete emergency dump when the other file is partial. Verify
the lineage, serial and resource IDs before recovery. Never push a partial
file. The example uses the emergency dump. Use `errored.tfstate` instead
when that is the complete copy.

On the Studio, export the usual absolute `NIX_CONFIG_LOCAL`. Set `channel`
to `apple-business-studio` for Studio recovery or `apple-business` for travel
recovery. Use the same channel for the derivation and the local backend.

```sh
(
  set -eu
  umask 077
  state="/private/var/lib/nix-${channel:?Select the failed channel}"
  tofu=$(membrake exec --label "nix-config: $channel" -- nix build --impure --no-link --print-out-paths ".#darwinConfigurations.example-mac.config.system.build.$channel.tofu")
  sudo -n "$tofu/bin/tofu" -chdir="$state" state push emergency.tfstate
)
```

Respect [lineage and serial checks](https://opentofu.org/docs/v1.11/cli/commands/state/push/).
After confirming the recovered state, archive both recovery files securely
outside the run directory and review a manual plan. If the log names a
leftover `run.*/errored.tfstate`, check that copy for completeness too.

### Provider migration

The [last release under this namespace](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/index.md)
is pinned in [provider.nix](../../modules/darwin/apple-business/provider.nix).
When the replacement ships, update the package and provider source, then run
`tofu state replace-provider neilmartin83/axm macadmins/axm` against each
affected local state before initializing with the new mirror and reviewing
a plan.
