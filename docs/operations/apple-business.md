# Apple Business delivery

Apple calls a list of recipients, apps and settings a **Blueprint**. The
Studio runs two manual OpenTofu commands with separate local state. Neither
activation nor a background service assigns a Mac. No machine identifier
is copied into the host configuration.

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
The travel Mac has no work sign-in. Its list has exactly one device and empty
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
| `onePassword.travelBootstrapReference` | `ConnectHost` (the unchanged `onePassword.connectHost`), `BootstrapToken`, `VaultID` and `ItemID` for the travel Mac token item |
| `onePassword.connectFallbackHost` | HTTPS origin of the Connect replica behind Cloudflare Access |
| `onePassword.connectFallbackClientIdReference` | Full Connect field reference for the Access client ID |
| `onePassword.connectFallbackClientSecretReference` | Full Connect field reference for the Access client secret |
| `onePassword.travelWarpReference` | `organization`, `auth_client_id`, `auth_client_secret` for device enrollment |
| `onePassword.travelLauncherReference` | The travel Mac’s preissued launcher `certificate` and `private_key` in PEM format |
| `appleBusiness.bootstrapUrl` | Anonymous HTTPS URL of the signed release asset. Set together with the digest |
| `appleBusiness.bootstrapRepository` | HTTPS clone URL the travel Mac reads from its managed enrollment settings. The signed package names no repository |
| `appleBusiness.bootstrapSha256` | SHA-256 printed when signing the versioned bootstrap package. With the API reference set, this enables the travel command. |

Before the wipe, use the Studio's owner session for both tokens. The
owner approves Touch ID once on the Studio. Service accounts cannot issue
Connect tokens. For each issuance, capture stdout in private temporary
storage (umask 077), store the fields through `nix-config-connect-item put`
and remove the temporary files. The [CLI reference](https://www.1password.dev/cli/reference/management-commands/connect#connect-token-create)
documents the per-vault permission suffixes.

1. Issue the travel Mac token with `nix-config-op-owner connect token create NAME
   --server S --vault DEDICATED,r --vault RUNTIME,r --vault BACKUP`.
   Repeat `--vault RUNTIME,r` for each vault needed to read configuration,
   launcher and runtime items. Only the Secure Note backup vault gets the
   server's full read/write access so setup can restore and save the note.
   Store the token in the `access-token` field addressed by `VaultID` and
   `ItemID`. The dedicated vault must contain only this item.
2. Issue the bootstrap token with `nix-config-op-owner connect token create
   NAME --server S --vault DEDICATED,r --expires-in 7d`. This token can
   only read the dedicated vault. Save it as `BootstrapToken` in the
   enrollment settings item outside that vault.

The Studio checks that `ConnectHost` exactly matches `onePassword.connectHost`,
uses only the declared HTTPS fallback origin and reads both Access fields
through Connect at command time. The travel Mac needs read access to these fields
for subsequent refreshes.

**Temporary exposure.** During setup, local processes can read these
managed preferences and Apple Business users with permission to inspect
the payload can see their contents. The installer copies inputs into a
private directory. That cannot protect Apple's original copy. The temporary
grant can retrieve the travel Mac's permanent Connect token. Treat that token,
the Access service credential and WARP enrollment credential as exposed
until [retirement](#after-setup). Never put them in Git, logs or Nix values.
Keep the state and recovery copies private even after rotation.

On the Studio, run `nix-config-issue-travel-launcher VAULT TITLE` once
using the vault and new item title from `onePassword.travelLauncherReference`.
[install-agent](../../modules/darwin/agent-launcher/src/bin/install-agent.rs)
generates the travel Mac's separate launcher key pair and stores it through Connect
from a temporary 0600 file. A matching title blocks reissuance. The Studio
uses the certificate for the privacy policy. The travel Mac verifies the key pair
on installation and rejects a different certificate on later activations.
The travel privacy profile carries the launcher's signing requirement in
a managed preference alongside the grants. Setup waits for that value to
match the enrollment settings before it starts installing software. This
checks delivery of the matching profile. Verify the actual permissions on
the enrolled Mac separately.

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
default for new Macs, the private Connect grant is current, the network
policy is ready, all three packages match, Xcode is licensed and a clean
build is installed. Use `./scripts/rebuild.sh`. A rebuild installs the
commands without running them. A travel plan with no new Mac must show
no device assignment. No operation here writes the default or releases a Mac.

### Supported hardware

Use any Apple silicon Mac. Apple [confirmed at WWDC25](https://developer.apple.com/videos/play/wwdc2025/102/)
that macOS Tahoe 26 was the final Intel release. [macOS 27](https://support.apple.com/127255)
requires Apple silicon. The [pinned Nixpkgs 26.05 release](https://github.com/NixOS/nixpkgs/blob/a07d4ce6bee67d7c838a8a5796e75dff9caa21ef/doc/release-notes/rl-2605.section.md#L53-L62)
still supports Intel with a deprecation warning. It is the last such release.
The travel configuration and progress utility target Apple silicon.

Apple's inventory exposes the Mac family and model, without a processor
field. No model list limits assignment. The installer checks for an existing
system, then checks the actual processor before installing anything or
reading setup preferences. A skipped installation records a non-secret
reason in the installer log and the private setup log. **Setup Your Mac**
shows it if a console session exists. Apple can deliver credentials and WARP
independently even in these cases. Start [retirement](#after-setup)
immediately on either skip.

### One-time operator assignment

Run the travel plan immediately after Configurator adds the travel Mac. The Mac
must already be assigned to Apple's built-in management service, but
outside every settings list. The command looks for a single Mac
added in the preceding 24 hours, checks its current record for release
and confirms the actual service. No match leaves the list absent. Two
matches stop the plan. An existing member stays selected on later runs.
Review the plan, then apply once when it shows that one eligible Mac.
Recheck the plan and Apple inventory after applying. There is no poller.

In the signed-in Apple Business session, at confirmation of the travel
list, select **Approve recently added devices for management without manual
review** if offered. Only first-time approvals qualify. The provider does
not expose this switch. If Apple requires review after enrollment, use
**Devices → Inventory**, review the enrollment details and match the Mac
certificate fingerprint before approval. Do not buy a subscription.
See [Apple's device enrollment rules](https://support.apple.com/guide/business/axma9a72e8a5/web).

Aim to assign before setup finishes. The owner continues through the
[normal screens](../setup/abm.md#travel-mac). Apple allows approval
after enrollment. It [documents automatic queuing](https://support.apple.com/guide/business/axmeeed343b0/web)
when packages are added for associated online Macs. It gives no deadline
or explicit reverse-order guarantee. Check delivery if the Mac is added
later. A normal desktop may appear before the setup window. Apple's
[general setup controls](https://support.apple.com/guide/deployment/depdeff4a547/web)
depend on the management service. The built-in guide does not document a
hold, an Apple Account pane skip or a permanent lock. Configurator adds a
[30-day release period](https://support.apple.com/guide/business/axm200a54d59/web)
starting at assignment and successful enrollment.

## Completion and retirement

The package runs at load and retries every two minutes. It waits for an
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
Apple, the remaining setup can finish. Rebuild after delivery to complete
its license and component checks.

### After setup

The operator runs this once after the completion marker and first real
Connect read are verified, or immediately on a report that setup skipped a
configured Mac, rejected Intel or otherwise cannot proceed. In a skipped
setup, do not wait for a success marker. Retire issued credentials without
installing any replacements on that Mac.

1. Set `appleBusiness.dropBootstrap = true` in private host settings,
   rebuild, review the travel plan and apply. This detaches both credential
   profiles and replaces their saved contents with harmless completion
   flags. It preserves Apple objects, permissions, packages and membership.
   Verify both original settings are gone on the travel Mac. Check the WARP
   connection and the HTTPS fallback again after policy removal.
2. Revoke the bootstrap grant using `nix-config-op-owner connect token delete
   NAME --server S` on the Studio. This requires the owner's Touch ID.
   Delete the retired enrollment item with `nix-config-connect-item delete
   VAULT TITLE`. Never delete the travel Mac's dedicated token item.
3. The exposed travel Mac token can read its own dedicated item. Revoke
   that token and confirm revocation **before** storing a replacement in
   the item. During a successful setup, issue the replacement into a private
   temporary file through the owner procedure above. Verify the new token
   independently, then publish it only once the old token is revoked.
   Update the travel Mac's cache with `nix-config-connect-set-token TOKEN_FILE`
   and verify access. Remove the temporary file. Owner token operations
   require Touch ID. On a skipped Mac, issue no replacement. Rotate
   the exposed Access and WARP enrollment credentials through their owning
   configurations. Update their Connect fields, refresh any consumers,
   verify routing and authentication, then revoke the superseded values.
   Check the Studio independently before revoking shared credentials.
4. After personal sign-in, verify Find My and read
   [Activation Lock status](https://developer.apple.com/documentation/applebusinessapi/get-the-activation-lock-status-information-for-an-orgdevice).
   Do not assume the Mac is locked. Issue fresh credentials and clear
   `dropBootstrap` only for another authorized setup.

## Loss or theft

Never release the device in Apple Business; release
[cannot be undone](https://support.apple.com/guide/business/release-devices-axmec4d28461/web).

1. Always lock it and revoke its WARP service token.
   - Lock: in the console, open the device and choose Protect, Lock,
     Confirm, or
     `POST /v1/mdmCommandExecutions` with `commandType` `DEVICE_LOCK`, the
     serial as the target and `channel` `DEVICE`
     ([reference](https://developer.apple.com/documentation/applebusinessapi/create-a-mdmcommandexecution)).
     The lock applies when the Mac next comes online.
   - WARP: remove that Mac from the home network repository's Zero Trust
     `devices`, then plan and apply. Then delete its existing device
     registration, which
     [otherwise stays connected](https://developers.cloudflare.com/cloudflare-one/team-and-resources/devices/device-registration/).
     Issue no replacement while the Mac is missing, and keep the enrollment
     item's fields as they are: the profile then carries a dead token. A new
     token would reach the stolen Mac through the same settings list.
2. Only if it was taken awake and unlocked, also revoke that Mac's own
   Connect token: `nix-config-op-owner connect token delete NAME --server S`
   (Touch ID). Never revoke other tokens.

Activation Lock on a supervised Mac is
[disallowed by default](https://support.apple.com/guide/security/activation-lock-security-sec0f8dfd030/web).
An MDM server can allow it with `ActivationLockAllowedWhileSupervised` in the
[Settings command](https://github.com/apple/device-management/blob/release/mdm/commands/settings.yaml).
Apple Business documents only
[turning it off](https://support.apple.com/guide/business/turn-off-activation-lock-axm812df1dd8/web).
Its API documents a read, the
[Activation Lock status](https://developer.apple.com/documentation/applebusinessapi/get-the-activation-lock-status-information-for-an-orgdevice),
and no way to set it. After setup step 4 settles whether Find My can lock the
travel Mac.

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
