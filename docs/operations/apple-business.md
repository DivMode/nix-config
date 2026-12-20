# Apple Business profile delivery

The [Darwin module](../../modules/darwin/apple-business) uses OpenTofu and
[axm v1.16.0](https://github.com/neilmartin83/terraform-provider-axm/tree/v1.16.0)
to manage a [custom configuration and blueprint](https://developer.apple.com/documentation/applebusinessapi).
[Enrollment](../setup/abm.md#travel-mac-mini) is separate. The Studio keeps
[NanoMDM](mdm.md).

## Host and API setup

Only `travel-mac` sets `appleBusiness.enable` and
`appleBusiness.manageOrganizationDefaults`. Keep the second option on
exactly one host. In that host's ignored `local.nix`, set
`onePassword.appleBusinessApiReference` to the item reference
`op://VAULT/ITEM`. An absent or null reference installs nothing.

Connect supplies [the runner](../../modules/darwin/apple-business/src/main.rs)
with `client_id`, `key_id` and `private_key` (the complete PEM) at runtime.
Only the OpenTofu command and its provider receive those values in their
environment, with scope
`business.api`. See [provider authentication](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/internal/provider/provider.go#L54-L58).
The [Nix build](../../modules/darwin/apple-business/provider.nix) disables
all reads and writes of axm's [OAuth disk cache](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/internal/client/client_oauth.go#L338-L478).
Assertions and tokens stay in memory. Each run gets a fresh mode-0700
temporary directory for OpenTofu metadata, removed on exit unless it holds
unsaved state.

## Rebuild

After `install-agent` creates the final profile, root reads the serial from
`ioreg` and looks up the [organization device](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/organization_device.md).
Both the [configuration](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/resources/configuration.md)
and [blueprint](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/resources/blueprint.md)
are named `nix-config <serial>`. Only that device gets the blueprint.
The [plan](../../modules/darwin/apple-business/configuration.nix) requires
an unreleased device with status `ASSIGNED`. Its [assigned server](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/organization_device_assigned_server_information.md)
must match the ID of the only `APPLE_MDM` entry in the
[service list](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/device_management_services.md).
If this fails, check the Mac's serial and ADE assignment in Apple Business.
The blueprint can be ready before enrollment so Setup Assistant can deliver it.

The mini also manages the organization's default for future Macs.
[Adoption](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/resources/default_device_assignment.md)
uses the current server ID. Even on creation [axm sends the full family list](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/internal/resources/default_device_assignment/crud.go).
The plan stops if another device family defaults to this service. Preserve
those assignments and review ownership before any change.

With state present, an unchanged SHA-256 over the generated JSON, profile,
serial and both store paths skips Connect and OpenTofu entirely. A change runs offline
`tofu init` from the Nix provider mirror and then `tofu apply`. Only a
successful apply records the digest. A failed sync leaves the rest of
activation running and fails `scripts/rebuild.sh` at the end. Inspect
`/var/log/nix-apple-business.log`. The hash gate does not detect changes
made in the console. Use a manual plan to check drift.

[Upstream estimates](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/README.md#api-rate-limit-information)
about 20 GETs per minute and 10 POSTs per hour. Budget at least five GETs
per plan for the device, its assignment, the services and the two object
lists used for recovery. The default owner reads the service details too.
Pagination, imports and refreshing resources add more requests. Space runs
at least an hour apart. A `Retry-After` over 60 seconds aborts the operation.

## Manual operations

Use `sudo -n /run/current-system/sw/bin/nix-config-apple-business plan` on
the enabled Mac. Replace `plan` with `apply` to reconcile deliberately.
Both bypass the hash gate. `destroy` auto-approves deletion of the managed
blueprint and configuration. In this release it drops the default assignment
from state without clearing it in Apple Business. The next enabled rebuild
will recreate managed objects.

To test a profile on the Studio without switching hosts, use the standalone
package. Export the usual absolute `NIX_CONFIG_LOCAL` for the Connect path.
Set `$item` to the item reference, with no field suffix. Keep the same
private scratch directory for both commands.

```sh
package=$(membrake exec --label "nix-config: apple-business" -- nix build --impure --no-link --print-out-paths .#apple-business-test)
state=$(sudo -n /usr/bin/mktemp -d /private/tmp/abm.XXXXXXXX)
profile=/private/var/lib/nix-agent/signing/privacy.mobileconfig
sudo -n "$package/bin/apple-business-test" apply "$profile" "$state" "$item"
sudo -n "$package/bin/apple-business-test" destroy "$profile" "$state" "$item"
```

This tests Apple's acceptance of the five payloads in a single unassigned
configuration. It uses separate `test.tfstate` and performs no device lookup,
blueprint change or default assignment. Retain the profile and test state
until destruction succeeds. Test success alone says nothing about delivery.

## Recovery and upgrades

The root-only directory `/private/var/lib/nix-apple-business` (0700) holds
`terraform.tfstate`, backups and `applied.sha256` (0600). Keep it private.
Local state suffices because each host owns its own objects and only one
owns the organization singleton.

### Lost state or interrupted creation

If state is missing, the next sync runs even when the digest matches.
Each plan looks for the exact name `nix-config <serial>` in the
[configurations](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/configurations.md)
and [blueprints](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/data-sources/blueprints.md).
For an object missing from state, OpenTofu [imports](https://opentofu.org/docs/v1.11/language/import/)
a single match by ID or creates the object if none exists. This also recovers
when [creation succeeds but the following read fails](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/internal/resources/configuration/crud.go).
Multiple matches stop the plan and report the IDs. Resolve the duplicate
names before retrying.

If an object was renamed, identify it before the next rebuild. Use the
wrapper's `tofu import` for each missing address, then review the plan.

```sh
tool=/run/current-system/sw/bin/nix-config-apple-business
sudo -n "$tool" import axm_configuration.privacy "$configuration_id"
sudo -n "$tool" import axm_blueprint.mac "$blueprint_id"
sudo -n "$tool" plan
```

The singleton has no importer in v1.16.0 and is adopted on apply as above.

### Failed state write

If [OpenTofu cannot save an apply](https://github.com/opentofu/opentofu/blob/v1.11.14/internal/backend/local/backend_apply.go),
the runner preserves `errored.tfstate` (0600) and blocks subsequent syncs.
Fix the storage problem, back up the state directory privately and verify
which state is current. To recover the deployment, use the pinned OpenTofu
from the checkout with the default local backend in the state directory.

```sh
tofu=$(membrake exec --label "nix-config: apple-business" -- nix build --impure --no-link --print-out-paths .#apple-business-test.tofu)
state=/private/var/lib/nix-apple-business
(
  umask 077
  sudo -n "$tofu/bin/tofu" -chdir="$state" state push errored.tfstate
)
```

Respect [lineage and serial checks](https://opentofu.org/docs/v1.11/cli/commands/state/push/).
After confirming the recovered state, archive the error file securely
outside the run directory and review a manual plan. If the log names a
leftover `run.*/errored.tfstate`, use that path as the source instead.
For a probe, recover `test-errored.tfstate` only into its own `test.tfstate`
using a separate local backend initialized with that explicit path.

### Provider migration

The [last release under this namespace](https://github.com/neilmartin83/terraform-provider-axm/blob/v1.16.0/docs/index.md)
is pinned in [provider.nix](../../modules/darwin/apple-business/provider.nix).
When the replacement ships, update the package and provider source, then run
`tofu state replace-provider neilmartin83/axm macadmins/axm` against each
affected local state before initializing with the new mirror and reviewing
a plan.
