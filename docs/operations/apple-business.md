# Apple Business delivery

Apple calls a list of recipients, apps and settings a **Blueprint**. The
owner chooses travel Macs in Apple Business. Two manual OpenTofu commands
on the Studio maintain the settings in separate local state. Neither
command chooses travel Macs. No machine identifier goes in the host configuration.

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
the travel token and refuses to edit a privacy profile shared with another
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

**Ongoing exposure.** Apple keeps delivering these settings after setup
and across erases. All travel Macs share the same Connect token, Access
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
a managed preference alongside the grants. Setup waits for that profile.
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

## Signing and portal registration

Build from the public checkout on macOS with Apple's Command Line Tools.
Set `NIX_CONFIG_LOCAL` to the absolute path of the Studio's ignored file
for the real signature. The self-test uses a temporary disposable key,
disables timestamping and checks for the expected untrusted signer.

```sh
membrake exec --label "nix-config: unsigned package" -- nix build --no-link --print-out-paths .#travel-bootstrap
membrake exec --label "nix-config: signature test" -- nix run .#sign-travel-bootstrap -- --self-test
membrake exec --label "nix-config: sign package" -- nix run --impure .#sign-travel-bootstrap -- nix-config-bootstrap-1.1.0.pkg
```

The signer uses nixpkgs `rcodesign`, Connect and a private temporary
directory. It prints the signed package's SHA-256 and checks the signature
with `pkgutil`. It has no upload step. Verify Developer ID Installer trust
before publishing. Attach **only the signed package** to a versioned public
release outside this repository: the signature names the signing
organization, which this public repository must not. Keep each URL immutable
and anonymously downloadable, and set it in `appleBusiness.bootstrapUrl`.
Bump [the version](../../bootstrap/metadata.nix) for a new asset.

The API lists packages. In the signed-in session, use
[**Devices → macOS Packages**](https://support.apple.com/guide/business/axm8e397e77d/web)
to register the two new packages in one pass. Keep the existing Cloudflare
One entry. For each new package, fill in Name, URL, Hash and Bundle ID
from this table, then select **Save**.

| Name | URL | SHA-256 | Bundle ID |
| --- | --- | --- | --- |
| `nix-config bootstrap 1.1.0` | `appleBusiness.bootstrapUrl` | Signed file's printed digest | `org.nix-config.bootstrap` |
| `swiftDialog 3.1.1` | `https://github.com/swiftDialog/swiftDialog/releases/download/v3.1.1/dialog-3.1.1-5000.pkg` | `58a77a5e963099c04e545c27f5b3abd8c2dbfdb6394101f31477a78242726c93` | `au.csiro.dialog` |
| `Cloudflare One 2026.9.3927.0` | `https://downloads.cloudflareclient.com/v1/download/macos/version/2026.9.3927.0` | `6e5a3b00be447d5cf64c44ca967fcc522638e07405f38d86814c39eb0056e02d` | `com.cloudflare.1dot1dot1dot1.macos` |

Use the package **receipt identifier** `org.nix-config.bootstrap` for the
bootstrap bundle ID. The package installs no app bundle. Set the signed
digest in `appleBusiness.bootstrapSha256`. The plan uses a single
`axm_packages` inventory and checks each unique name, URL, SHA-256 and
bundle ID set against [the release metadata](../../bootstrap/metadata.nix)
and the two local settings.
The protected log names missing, ambiguous or mismatched packages.

In **Devices → Managed Apps → Xcode → Configuration**, choose automatic
installation when assigned to a user and save. [Apple describes this setting](https://support.apple.com/guide/business/axmf6ab5d3eb/web)
for users. Verify actual download on the device. The provider can attach a
licensed app but cannot set this switch. Keep the existing Xcode license.

Xcode comes through Apps and Books, which licenses even free apps only after
the organization's [tax status](https://support.apple.com/guide/business/axmb43b66449/web)
is approved (**Settings → Organization → Apps and Books → Edit**). The plan
looks up Xcode in `axm_apps`. Two matches stop the plan. With none, a
manual `plan` warns. A license alone cannot deliver Xcode to an unassigned
Mac. The travel host uses Command Line Tools until Xcode arrives.

The WARP client
uses the [managed deployment](https://developers.cloudflare.com/cloudflare-one/team-and-resources/devices/cloudflare-one-client/deployment/mdm-deployment/)
settings in `com.cloudflare.warp`. The default daemon tunnel reaches Connect
through private routing. Configure the route and enrollment policy before
the wipe. The two static profiles allow alerts and register the signing team
for both `com.cloudflare.1dot1dot1dot1.macos.warp.daemon` and
`com.cloudflare.warp.updater`.

## Rebuild

Before allowing an erase, verify the built-in Apple Business service is the
default for new Macs, the travel token can read its own item, the network
policy is ready, all three installers are available and verified, Xcode
is licensed and a clean build is installed. Use `./scripts/rebuild.sh`.
A rebuild installs the commands without running them. Check registered
packages against the signed release during the first web session. No
operation here writes the default or releases a Mac.

### Supported hardware

Use any Apple silicon Mac. Apple [confirmed at WWDC25](https://developer.apple.com/videos/play/wwdc2025/102/)
that macOS Tahoe 26 was the final Intel release. [macOS 27](https://support.apple.com/127255)
requires Apple silicon. The [pinned Nixpkgs 26.05 release](https://github.com/NixOS/nixpkgs/blob/a07d4ce6bee67d7c838a8a5796e75dff9caa21ef/doc/release-notes/rl-2605.section.md#L53-L62)
still supports Intel with a deprecation warning. It is the last such release.
The travel configuration and progress utility target Apple silicon.

The installer checks for an existing system and verifies the processor
before installing anything or reading setup preferences. A skipped
installation records a non-secret
reason in the installer log and the private setup log. **Setup Your Mac**
shows it if a console session exists. Apple can deliver credentials and WARP
independently even in these cases. A skip stops the installer only.
Confirm the list still contains only intended Macs.

### Choosing travel Macs

Add the Mac with Configurator first. Apple's [instructions](https://support.apple.com/guide/business/axm200a54d59/web)
end with **Shut Down**. Turn the Mac straight back on, finish setup and
log in. Personal Apple Account sign-in is optional, including during setup.
The [installer](../../scripts/bootstrap.sh) waits for a local administrator
at the console. The [window](../../bootstrap/progress/src/main.rs) checks
the same local user and runs in that login session. Neither checks iCloud.
The web session can happen independently any time after the Mac
appears in Apple Business, including after login.

**First Mac only.** In the same signed-in session as package registration,
open [Devices → Blueprints](https://support.apple.com/guide/business/axm0d43737a4/web)
and choose **Add → Custom Blueprint → Continue**. Name the list
`nix-config travel-mac`, select only the new Mac under **Devices** and
leave users and groups empty. Save. Never add the Studio, even temporarily.
The first travel plan proposes importing the list by exact name. Review
and apply the settings once, then check the three packages, Xcode and all
five configurations.
Confirm a second plan proposes no changes.

**Each later Mac.** On the phone, open **Devices → Blueprints →
nix-config travel-mac → Devices**, add the new Mac and save. Existing
members stay on the list. [Normal setup](../setup/abm.md#travel-mac)
can continue throughout.
No agent, Studio job or repository change is needed. After an erase, check
that the Mac is still listed before relying on delivery.

OpenTofu ignores travel device changes, including removals. It checks
for direct device overlap with the Studio list and rejects users or groups
on the travel list. These checks run at sync time. They cannot prevent
the portal from sending settings immediately after a mistaken selection
or detect indirect membership through a work account. Keep personal
Apple Accounts separate from the Studio work sign-in.

In the signed-in Apple Business session, at confirmation of the travel
list, select **Approve recently added devices for management without manual
review** if offered. Only first-time approvals qualify. The provider does
not expose this switch. If Apple requires review after enrollment, use
**Devices → Inventory**, review the enrollment details and match the Mac
certificate fingerprint before approval. Do not buy a subscription.
See [Apple's device enrollment rules](https://support.apple.com/guide/business/axma9a72e8a5/web).

Apple allows approval after enrollment. It [documents automatic queuing](https://support.apple.com/guide/business/axmeeed343b0/web)
when packages are added for associated online Macs. It gives no deadline
or explicit reverse-order guarantee. Check delivery if the Mac is added
later. A normal desktop may appear before the setup window. Configurator adds a
[30-day release period](https://support.apple.com/guide/business/axm200a54d59/web)
starting at assignment and successful enrollment.

## Completion

The installer starts on delivery, even after login. At the first active
administrator session it starts the window and checks for setup and privacy
settings every second. Out-of-order delivery keeps the same attempt running.
The two-minute retry schedule handles failures. It unloads after success.
If Apple delivers the window app late, the
progress helper can still show completion during the same login. A retry
can resume an activated system only when the installed generation carries
the unattended marker and the private setup state matches. A manual switch
omits that marker and stops retries. The installer waits for an
administrator at the console, checks network access, prepares the travel
volume and runs the [multi-user Nix installer](https://nix.dev/manual/nix/2.19/installation/installing-binary)
as that account. A validated temporary sudoers rule for that UID expires
after four hours even if a power failure prevents cleanup. The daemon
removes it on exit. Each attempt checks the APFS container, mount point
and volume UUID, then checks that the Nix daemon answers as the user.
If the installed daemon is unloaded, setup loads its existing plist once
and checks the store again. An unmounted store, missing plist or unresponsive
loaded daemon stops the attempt for repair. The daemon reads the
`org.nix-config.bootstrap` settings and uses macOS curl to fetch the travel Mac's
token through Access over verified HTTPS without redirects. A private
0600 header file holds the bearer and both Access headers. Setup verifies
the returned vault and item IDs before selecting `access-token`. A root-written
0600 file on stdin supplies the user setup process, which validates and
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

Check `/var/log/nix-config-bootstrap.log` (root, 0600) and
`/private/var/db/nix-config-bootstrap/done`. Verify the activated host is
`travel-mac`, the managed profiles are present, the network client is
connected and the privacy settings match the travel Mac’s launcher certificate. The marker
prevents a second bootstrap. The setup window reads only progress counts
and fixed descriptions from the private log. If Xcode is waiting for
Apple, the remaining setup can finish. An optional simulator or Metal
download can also finish on a later rebuild. Rebuild after delivery to
complete the license and component checks.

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
sudo -n /run/current-system/sw/bin/nix-config-apple-business plan
sudo -n /run/current-system/sw/bin/nix-config-apple-business apply
```

## Recovery and upgrades

State lives in `/private/var/lib/nix-apple-business-studio` and
`/private/var/lib/nix-apple-business`. Treat both as credentials.
After an ambiguous creation or lost state, review a fresh plan. Unique
names allow automatic import. Duplicates require reconciliation before
applying. Never destroy a remote object to repair local state.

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
