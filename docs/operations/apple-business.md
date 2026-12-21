# Apple Business profile delivery

The [Darwin module](../../modules/darwin/apple-business) uses OpenTofu and
[axm v1.16.0](https://github.com/neilmartin83/terraform-provider-axm/tree/v1.16.0)
to manage [custom configurations and blueprints](https://developer.apple.com/documentation/applebusinessapi).
The Studio (`example-mac`) publishes both blueprints. The mini never runs
these syncs. The Studio needs only its own generated privacy profile and
the API reference. The travel sync also requires the signed package digest.

## Studio enrollment

1. Before sign-in, the operator selects **Devices → Management Services →
   Device Enrollment → Enroll as an organization-owned device** for Mac in
   Apple Business. [Account-driven Device Enrollment](https://support.apple.com/guide/business/axma9a72e8a5/web)
   supervises an existing Mac running macOS 14.1 or later without erasing
   it. Personal-device enrollment leaves it unsupervised.
2. **The owner's only step** is to [sign in](https://support.apple.com/guide/deployment/dep4d9e9cd26/web)
   with the business Managed Apple Account under **System Settings →
   General → Device Management → Sign In to Work or School Account**.
3. Once the Studio appears in Apple Business, the operator sets
   `appleBusiness.studioSerial` in the Studio's ignored `local.nix` to the
   serial in the organization device list and runs `./scripts/rebuild.sh`.
   This takes the Studio's own `/private/var/lib/nix-agent/signing/privacy.mobileconfig`
   from launcher activation and syncs it to the `nix-config mac-studio`
   blueprint. It carries no packages, apps or travel enrollment settings.

Apple Business rejects a blueprint without members, so without a serial the
sync warns, keeps the configuration current and creates no blueprint.
A configured serial must match an unreleased organization device.
After account-driven enrollment, verify device assignment and report any
rejection by Apple without attempting a workaround.

Verify delivery on the Studio with `sudo -n /usr/bin/profiles show -type configuration`.
Look for `org.nix-config.agent-launcher.privacy`, the launcher requirement
and the [Apple Events](https://developer.apple.com/documentation/devicemanagement/privacypreferencespolicycontrol/services-data.dictionary)
[sender and receiver](https://developer.apple.com/documentation/devicemanagement/privacypreferencespolicycontrol/services-data.dictionary/identity)
from the T3 launcher to `com.openai.sky.CUAService`. Exercise the protected
workflow before leaving the Studio headless.

For **each** blueprint ID, page through
[`GET /v1/blueprints/{id}/relationships/orgDevices`](https://developer.apple.com/documentation/applebusinessapi/get-all-orgdevice-ids-for-a-blueprint).
Check that each Mac appears only in its own blueprint. Before assigning a
device, each plan looks up the other blueprint by its fixed name and checks
its current devices, even if a serial change has yet to sync. Both plans
reject matching serials or overlapping devices. Recheck after enrollment
or reassignment.

## Host and API setup

Set the following in the Studio's ignored `local.nix` using the
[template](../../local.example.nix). Use item references without a field
suffix except for the two Access field references. Keep all credential
values out of Nix. An absent or null API reference disables both syncs.
The first row enables Studio delivery. The remaining rows prepare the mini.

| Setting | Required value or Connect item fields |
| --- | --- |
| `onePassword.appleBusinessApiReference` | `client_id`, `key_id`, `private_key` |
| `onePassword.installerSigningReference` | `certificate` (the Developer ID Installer certificate) and `private_key` (its unencrypted PKCS#8 key), each in PEM format, for signing only. The signer checks that they match |
| `onePassword.travelBootstrapReference` | `ConnectHost` (the unchanged `onePassword.connectHost`), `BootstrapToken`, `VaultID` and `ItemID` for the mini token item |
| `onePassword.connectFallbackHost` | HTTPS origin of the Connect replica behind Cloudflare Access |
| `onePassword.connectFallbackClientIdReference` | Full Connect field reference for the Access client ID |
| `onePassword.connectFallbackClientSecretReference` | Full Connect field reference for the Access client secret |
| `onePassword.travelWarpReference` | `organization`, `auth_client_id`, `auth_client_secret` for device enrollment |
| `onePassword.travelLauncherReference` | Dedicated mini launcher `certificate` and `private_key` in PEM format |
| `appleBusiness.travelSerial` | Mini serial once Configurator has added it. Omit or use null until then; no travel blueprint exists without it |
| `appleBusiness.bootstrapUrl` | Anonymous HTTPS URL of the signed release asset. Set together with the digest |
| `appleBusiness.bootstrapRepository` | HTTPS clone URL the mini reads from its managed enrollment settings. The signed package names no repository |
| `appleBusiness.bootstrapSha256` | SHA-256 printed when signing the versioned bootstrap package. With the API reference set, this enables travel sync. Incomplete travel settings then fail its gate. |

Before the wipe, use the Studio's owner session for both tokens. The
owner approves Touch ID once on the Studio. Service accounts cannot issue
Connect tokens. For each issuance, capture stdout in private temporary
storage (umask 077), store the fields through `nix-config-connect-item put`
and remove the temporary files. The [CLI reference](https://www.1password.dev/cli/reference/management-commands/connect#connect-token-create)
documents the per-vault permission suffixes.

1. Issue the mini token with `nix-config-op-owner connect token create NAME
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
through Connect at sync time. The mini needs read access to these fields
for subsequent refreshes.

The signed package is the same for every Mac and names no host or
repository. The bootstrap profile supplies `Repository`, `Host` (a
`darwinConfigurations` name the bootstrap checks in the cloned flake) and
`DataVolume`: `internal` creates or verifies an APFS volume on the boot
container, as on the mini, and `external` waits for an attached drive at
`/Volumes/Data`. A missing or invalid value stops the run until it appears.

**The world-readable bootstrap profile contains both the bootstrap token and
the Access credentials**, which alone cannot read Connect and are removed
from managed preferences when the profile is dropped after setup.
Anyone with both can fetch the mini token while the grant is live.
Use a trusted single-user enrollment environment and a short-lived grant.
Limit the WARP service token to enrollment. Both profiles pass through
Apple Business. OpenTofu state and backups contain the full profile contents
even when the plan marks them sensitive. Keep them root-only, mode 0600.

On the Studio, run `nix-config-issue-travel-launcher VAULT TITLE` once
using the vault and new item title from `onePassword.travelLauncherReference`.
[install-agent](../../modules/darwin/agent-launcher/src/bin/install-agent.rs)
generates the mini's separate launcher key pair and stores it through Connect
from a temporary 0600 file. A matching title blocks reissuance. The Studio
uses the certificate for the privacy policy. The mini verifies the key pair
on installation and rejects a different certificate on later activations.

The Studio backup must include the launcher reference and use the same
account path. When deriving a travel note, setup replaces the Studio's
`onePassword.connectReference` with `op://<VaultID>/<ItemID>/access-token`
from enrollment. A restored note must already match. Setup checks those
references and evaluates the host before saving or installing a note.

Connect supplies [the runner](../../modules/darwin/apple-business/src/main.rs)
with `client_id`, `key_id` and `private_key` (the complete PEM) at runtime.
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
membrake exec --label "nix-config: sign package" -- nix run --impure .#sign-travel-bootstrap -- nix-config-bootstrap-1.0.0.pkg
```

The signer uses nixpkgs `rcodesign`, Connect and a private temporary
directory. It prints the signed package's SHA-256 and checks the signature
with `pkgutil`. It has no upload step. Verify Developer ID Installer trust
before publishing. Attach **only the signed package** to a versioned public
release outside this repository: the signature names the signing
organization, which this public repository must not. Keep each URL immutable
and anonymously downloadable, and set it in `appleBusiness.bootstrapUrl`.
Bump [the version](../../bootstrap/metadata.nix) for a new asset.

The API lists packages. Register both in the portal before sync using these
exact names, HTTPS URLs, SHA-256 values and bundle IDs.

| Name | URL | SHA-256 | Bundle ID |
| --- | --- | --- | --- |
| `nix-config bootstrap 1.0.0` | `appleBusiness.bootstrapUrl` | Signed file's printed digest | `org.nix-config.bootstrap` |
| `Cloudflare One 2026.9.3927.0` | `https://downloads.cloudflareclient.com/v1/download/macos/version/2026.9.3927.0` | `6e5a3b00be447d5cf64c44ca967fcc522638e07405f38d86814c39eb0056e02d` | `com.cloudflare.1dot1dot1dot1.macos` |

Use the package **receipt identifier** `org.nix-config.bootstrap` for the
bootstrap bundle ID. The package installs no app bundle. Set the signed
digest in `appleBusiness.bootstrapSha256`. The plan uses a single
`axm_packages` inventory and checks each unique name, URL, SHA-256 and
bundle ID set against [the release metadata](../../bootstrap/metadata.nix)
and the two local settings.
The protected sync log names missing, ambiguous or mismatched packages.

Xcode comes through Apps and Books, which licenses even free apps only after
the organization's [tax status](https://support.apple.com/guide/business/axmb43b66449/web)
is approved (**Settings → Organization → Apps and Books → Edit**). The API
role cannot read `GET /v1/apps`, because any Apps and Books permission also
grants the subscription's billing settings. So the blueprint's `app_ids`
carries Xcode's pinned App Store ID, `xcodeId` in
[the release metadata](../../bootstrap/metadata.nix). Apple's
[add apps to a blueprint](https://developer.apple.com/documentation/applebusinessapi/add-apps-to-a-blueprint)
example uses App Store IDs. The provider exposes no license count, so sync
checks the resulting blueprint's `app_license_deficient` flag and fails when
Xcode cannot be licensed. The mini never runs `mas` for
Xcode. Until delivery it keeps the Command Line Tools, and the first
activation after delivery selects Xcode and runs its first-launch tasks.

The WARP client
uses the [managed deployment](https://developers.cloudflare.com/cloudflare-one/team-and-resources/devices/cloudflare-one-client/deployment/mdm-deployment/)
settings in `com.cloudflare.warp`. The default daemon tunnel reaches Connect
through private routing. Configure the route and enrollment policy before
the wipe. The two static profiles allow alerts and register the signing team
for both `com.cloudflare.1dot1dot1dot1.macos.warp.daemon` and
`com.cloudflare.warp.updater`.

## Rebuild

For the travel mini, prepare the default assignment on the Studio before Configurator runs.
Without a serial, sync warns, keeps the configurations and package
checks and organization default current, and creates no blueprint: Apple
Business rejects one without members. Removing a serial later fails the sync
rather than deleting a live blueprint.
After Configurator finishes, keep the mini powered off, set the serial
and rebuild the Studio before enrollment. The Studio looks up the mini's
[organization device](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/organization_device.md).
Both the [configuration](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/resources/configuration.md)
and [blueprint](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/resources/blueprint.md)
are named `nix-config travel-mac`. Only that device gets the blueprint.
The plan explicitly clears existing user and group assignments on import.
The [plan](../../modules/darwin/apple-business/configuration.nix) requires
an unreleased device with status `ASSIGNED`. Its [assigned server](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/organization_device_assigned_server_information.md)
must match the ID of the only `APPLE_MDM` entry in the
[service list](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/device_management_services.md).
If this fails, check the Mac's serial and ADE assignment in Apple Business.
The blueprint can be ready before enrollment so Setup Assistant can deliver it.

The travel sync also manages the organization's default for future Macs.
[Adoption](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/resources/default_device_assignment.md)
uses the current server ID. Even on creation [axm sends the full family list](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/internal/resources/default_device_assignment/crud.go).
The plan stops if another device family defaults to this service. Preserve
those assignments and review ownership before any change.

The Studio sync reads its local profile. The travel sync reads the mini's
launcher certificate and active profile fields through Connect. Each has
its own state, receipt and rebuild check. With state present, an unchanged
SHA-256 over the generated JSON, rendered profiles, recipient inputs and
tool paths skips API credentials and OpenTofu. Rotation changes the digest.
A change runs offline `tofu init` from the Nix provider mirror and then `tofu apply`. Only a
successful apply records the digest. A failed sync leaves the other sync
and activation running. Both checks report failures at the end of
`scripts/rebuild.sh`. Inspect `/var/log/nix-apple-business-studio.log` for
the Studio and `/var/log/nix-apple-business.log` for travel. The hash gate does not detect changes
made in the console. Use a manual plan to check drift.

[Upstream estimates](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/README.md#api-rate-limit-information)
about 20 GETs per minute and 10 POSTs per hour. Budget at least eight GETs
for an assigned device, its assignment, the services and service details,
and inventories of apps, packages, configurations and blueprints.
Reading an existing peer blueprint adds seven GETs for its metadata and
relationships. Pagination, imports and resource refreshes add more requests.
Space runs at least an hour apart. A `Retry-After` over 60 seconds aborts the operation.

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
`org.nix-config.bootstrap` settings and uses macOS curl to fetch the mini's
token through Access over verified HTTPS without redirects. A private
0600 header file holds the bearer and both Access headers. Setup verifies
the returned vault and item IDs before selecting `access-token`. A root-written
0600 file on stdin supplies the user setup process, which validates and
atomically publishes the token and fallback cache before the first activation.

The mini keeps the same Connect primary address as the Studio. Because a
[travel network can overlap a private route](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/private-net/cloudflared/connect-cidr/#router-configuration),
setup and Home Manager set `OP_CONNECT_PRIMARY_TUNNEL_ONLY=1` so the reader
binds the primary socket to a `utun` interface before connecting. If traffic
would route locally, for example while WARP is down, the reader uses the
cached HTTPS Access fallback or fails closed. At home the mini's LAN is a
different range from the routed private network, so WARP normally carries the
primary there too. The work monorepo's SST provider reads `OP_CONNECT_HOST`
directly and is outside this repository.
**Run deploys from the mini only while WARP is connected.**

Check `/var/log/nix-config-bootstrap.log` (root, 0600) and
`/private/var/db/nix-config-bootstrap/done`. Verify the activated host is
`travel-mac`, the managed profiles are present, the network client is
connected and the privacy profile matches the mini launcher. The daemon
unloads after success and the marker prevents a second bootstrap.

### After setup

Retire the bootstrap grant as soon as the marker is verified. The travel Mac
counts as ready only after steps 1 to 3. Nothing on the mini runs them; the
operator on the Studio does, in this order:

1. Set `appleBusiness.dropBootstrap = true` and run `scripts/rebuild.sh`. The
   sync removes the bootstrap profile from the blueprint, and with it the
   bootstrap token, the Access fallback credentials and the enrollment IDs in
   managed preferences. Confirm with the travel `plan` that no bootstrap
   configuration remains. The option defaults to false, and it keeps the
   other profiles and both packages.
2. Delete the bootstrap token on the server, not only at its expiry:
   `nix-config-op-owner connect token delete NAME --server S`, with the name
   used at issuance. This needs the owner's Touch ID.
3. Delete the enrollment settings item:
   `nix-config-connect-item delete VAULT TITLE`, from
   `onePassword.travelBootstrapReference`. With `dropBootstrap` set, nothing
   reads it.
4. Test Activation Lock: sign in to iCloud on the mini, turn on Find My,
   then read `isLocked` and `lockType` from
   [`GET /v1/orgDevices/{id}/activationLockStatus`](https://developer.apple.com/documentation/applebusinessapi/get-the-activation-lock-status-information-for-an-orgdevice).
   An unlocked status is a known limit. An erased mini still re-enrolls,
   supervised and lockable, once the 30-day
   [provisional period](https://support.apple.com/guide/business/add-devices-using-apple-configurator-axm200a54d59/web)
   after successful assignment and enrollment has passed. It receives the blueprint below, but no
   1Password secret. It loses home network access once its WARP token is
   revoked and its registration deleted.

For another wipe, issue a fresh bootstrap token and item, clear
`dropBootstrap` and rebuild before enrollment.

After retirement, a Mac that is erased and re-enrolls into the travel blueprint
receives:

- the privacy, notification and service-management profiles;
- the WARP profile, whose service token is useless once revoked;
- both packages and, when licensed, Xcode.

None of them carries a 1Password secret. The launcher key reaches the mini only
through Connect during setup. The bootstrap package waits indefinitely, because
its managed settings are gone.

The WARP profile's per-device service token still registers that Mac on the
home Servers network. Connect refuses it without a token, but other servers
there answer. A [registration](https://developers.cloudflare.com/cloudflare-one/team-and-resources/devices/device-registration/)
returns while the token is in the enrollment policy.

## Loss or theft

Never release the device in Apple Business; release
[cannot be undone](https://support.apple.com/guide/business/release-devices-axmec4d28461/web).

1. Always lock it and revoke its WARP service token. An erased Mac
   re-enrolls and receives the WARP profile again.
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
     token would reach the stolen Mac through the same blueprint, and a
     missing or invalid field fails the travel sync and the Studio rebuild.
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
mini.

## Manual operations

Use `sudo -n /run/current-system/sw/bin/nix-config-apple-business-studio plan`
for the Studio or `sudo -n /run/current-system/sw/bin/nix-config-apple-business plan`
for travel. Replace `plan` with `apply` to reconcile deliberately.
Both bypass the hash gate. `destroy` auto-approves deletion of the managed
blueprint and configurations. In this release it drops the default assignment
from state without clearing it in Apple Business. The next enabled rebuild
will recreate managed objects.

## Recovery and upgrades

Recover only the channel that failed. Match its rebuild check to the state
directory and pinned OpenTofu derivation in the same row. Run recovery on
the Studio, which owns both backends.

| Blueprint | Channel | State directory | OpenTofu derivation |
| --- | --- | --- | --- |
| Studio | `apple-business-studio` | `/private/var/lib/nix-apple-business-studio` | `.#darwinConfigurations.example-mac.config.system.build.apple-business-studio.tofu` |
| Travel | `apple-business` | `/private/var/lib/nix-apple-business` | `.#darwinConfigurations.example-mac.config.system.build.apple-business.tofu` |

Each directory holds its own `terraform.tfstate`, backups and `applied.sha256`
(0600 in a root-only 0700 directory). Old backups can contain retired credentials.

### Lost state or interrupted creation

An interrupted apply or a failure after creation starts leaves
`apply.pending` and blocks automatic retries. Check the root-only log for
a failed state write first. After recovering any unsaved state, run a
manual plan and verify the IDs before applying. A successful manual apply
clears the marker.

If state alone is missing, the next sync runs even when the digest matches.
Only this code creates objects with these fixed names, so it can recover
them by name after state loss, and the first manual `apply` reports what it
created or imported (automatic `sync` suppresses this output).
The Studio plan matches `nix-config mac-studio`. Travel looks for the exact
base name `nix-config travel-mac` and the active `bootstrap`, `warp`, `services`
and `notifications` suffixes in the
[configurations](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/configurations.md)
and [blueprints](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/blueprints.md).
For an object missing from state, OpenTofu [imports](https://opentofu.org/docs/v1.11/language/import/)
a single match by ID or creates the object if none exists. This also recovers
when [creation succeeds but the following read fails](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/internal/resources/configuration/crud.go).
Multiple matches stop the plan. Resolve the duplicate
names before retrying.

Blueprint adoption and the blueprint import below need the channel's serial set.

If an object was renamed, identify it before the next rebuild. Set the
shell variable `channel` from the table above. Use that wrapper's
`tofu import` for each missing address, then review the plan.

```sh
tool="/run/current-system/sw/bin/nix-config-${channel:?Select the failed channel}"
sudo -n "$tool" import axm_configuration.privacy "$configuration_id"
sudo -n "$tool" import 'axm_blueprint.mac[0]' "$blueprint_id"
sudo -n "$tool" plan
```

The travel default assignment has no importer in v1.16.0 and is adopted on apply.

### Failed state write

If [OpenTofu cannot save an apply](https://github.com/opentofu/opentofu/blob/v1.11.14/internal/backend/local/backend_apply.go#L331-L365),
the runner preserves any `errored.tfstate` and writes any emergency JSON
from stderr to `emergency.tfstate` in the failed channel's state directory.
Both are root-only 0600 files and either blocks that channel's sync.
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
