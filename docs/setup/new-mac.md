# New Mac setup

This documents bootstrap and its current limitations. The public repository
contains no personal or machine identity.

## One command

For a travel Mac, follow [Set up a Mac](abm.md#set-up-a-mac).
The [travel Mac command](#travel-mac) is a recovery fallback only.

1. In Setup Assistant, create the macOS account with the same short name as
   the Mac it replaces (the stored `local.nix` names it). Any computer name is fine; the configuration never sets or uses it.
2. Plug in the external `Data` drive and join the network the 1Password Connect
   server is on.
3. In Terminal:

   ```sh
   curl -fsSL https://raw.githubusercontent.com/DivMode/nix-config/main/scripts/bootstrap.sh | bash -s -- --repository https://github.com/DivMode/nix-config.git --host example-mac
   ```

   On a Mac with no nix-darwin system yet, setup stops unless `--host` names
   the host (`example-mac` for the Studio, `travel-mac` for the travel Mac).

4. When asked, paste the Connect URL (`onePassword.connectHost` in the
   host's backup, or the Studio's note for the first travel Mac setup) and the
   Connect token (the `access-token` field of the Connect server's credentials
   item in 1Password). Copy them on a phone or the web, then use Cmd-V on the
   Mac via Universal Clipboard. Type your Mac password once when asked.
5. Grant the macOS permissions listed in the manual checklist below.

`scripts/bootstrap.sh` installs Apple's Command Line Tools and Nix without
prompts, clones or updates this repository at `/Volumes/Data/Developer/nix-config`,
and runs `scripts/setup-mac.sh`. The wizard writes the Connect environment
(`~/.config/op/connect.env`, mode 600; the token never reaches `.setup-mac.env`),
restores the selected host's Secure Note through Connect, and checks the
host, account, home and architecture before installing the system. Then it runs
`scripts/rebuild.sh`.
macOS owns the computer name. The wizard needs no 1Password desktop
application, CLI or service account.

Each Mac backs up its own `local.nix` after activation. The Studio keeps
`nix-config local.nix`, the mini uses `nix-config local.nix (travel-mac)`
and the MacBook uses `nix-config local.nix (travel-macbook)`.
A missing `host` field means `example-mac` for existing Studio files.

## Travel Mac

If managed setup is unavailable, first ensure the dedicated `Data` volume is
mounted. On the Studio, [issue the travel Mac's launcher identity](../operations/apple-business.md#host-and-api-setup)
once and include `onePassword.travelLauncherReference` in the Secure Note
that setup will restore or derive from. The travel Mac's token must be able to
read that item before the first switch. For a typed token, WARP must route
the Connect primary through a tunnel. If the primary routes locally, provision
the [complete Connect environment](#first-generation) before the wizard.
The travel host gets Xcode through Apps and Books once licensed; setup
continues with the Command Line Tools until then. Use the same macOS account
short name as on the Studio. The wizard checks it,
the home directory and the architecture against the travel Mac's `local.nix`.
If the travel Mac has no Secure Note yet, first export `SETUP_CONNECT_REFERENCE`
as `op://<VaultID>/<ItemID>/access-token` using the travel Mac's own token item.
Setup refuses to create the note without it or with the Studio's item.
In step 3, pass the host through to `scripts/setup-mac.sh --host travel-mac`.

```sh
curl -fsSL https://raw.githubusercontent.com/DivMode/nix-config/main/scripts/bootstrap.sh | bash -s -- --repository https://github.com/DivMode/nix-config.git --host travel-mac
```

Both Macs use the same application settings. The Studio alone runs the
macOS and Linux GitHub runners, the release sockets and BareDeck
release automation. A second runner supervisor could delete the Studio's
registrations, and two release jobs could try to publish the same tag.
Only the Studio enables Remote Login for [FileVault unlock after a power
cut](../operations/t3-host.md#recovery-after-an-outage). It denies all SSH
logins after boot.

If the travel Mac's note is missing, setup reads the Studio note once, removes
`githubRunners`, `ciRunnerVms`, `releaseSockets` and `repositoryAudit`, and sets
`host = "travel-mac";`. It sets the travel Mac's `onePassword.connectReference`
from the enrollment profile or the exported reference. It reimports the
private file, checks that every other value survived and saves the travel Mac's
note through Connect. Later setups
restore that note unchanged. A host mismatch or any of those Studio-only
fields on the travel Mac stops evaluation.

The MacBook also drops the desktop's `power` and `homeVpn` settings and
sets `laptop = true;`. The mini inherits `power.startOnPowerConnect = true` on first setup.
[Activation](../../modules/darwin/power.nix) enables
[automatic startup when power returns](https://support.apple.com/125517),
including after a power failure. If `pmset -g cap` lacks
`autorestartatconnect`, activation enables restart after power failure
only if the Mac supports `autorestart`. Otherwise it skips both settings.

For automatic setup, see [Set up a Mac](abm.md#set-up-a-mac).
Apple Business (the MDM) sends the permissions profile.
Use the manual checks below to verify it.

## Manual fallback

If neither a host note nor a Studio note is available, write a **complete**
`local.nix` before running the wizard. Copy `local.example.nix` and fill
every required field with real values, including the Git
signing key's public key and its `git.signingKeyReference` (the placeholders
below are rejected). Place it in the clone and run the one command again; the
wizard keeps a complete `local.nix` that matches this Mac.

### Create the local host input

Copy the public template:

```sh
cp local.example.nix local.nix
```

For a manual first switch, fill these Mac fields. On the travel Mac, also
set `host = "travel-mac";` and remove the Studio-only fields listed above.
On the mini set `power.startOnPowerConnect = true;`. On the MacBook set
`laptop = true;` and omit `homeVpn` and `power`.

- `user`: short macOS account name;
- `system`: `aarch64-darwin`;
- `homeDirectory`: absolute `/Users/<account>` path;

On the travel Mac, set `onePassword.travelLauncherReference` to the same
`op://<vault>/<item>` reference the Studio used to build the privacy profile.
Set `onePassword.connectReference` to the travel Mac's own token field and use
the Studio's primary URL, fallback origin and Access field references.
Evaluation rejects a missing launcher reference even during manual recovery.

For a Studio bootstrap, the public Git and 1Password placeholders can remain for the first switch.
They are structurally valid bootstrap values, not credentials and not a usable
signing identity.

After the first switch, replace them (copy the values from the old Mac's
`local.nix`, or from 1Password on the web or a phone):

- `git.name`: public author name embedded in commits;
- `git.email`: Git-host-verified address embedded in commits;
- `git.signingKey`: Ed25519 SSH **public** key used for signing;
- `git.signingKeyReference`: reference to that same item's private key, ending
  in `/private key?ssh-format=openssh`, readable by the Connect token;

The email is not secret: Git embeds it in every commit and local Nix evaluation
places it in the Nix store. Use a GitHub privacy address if public commits must
not expose a personal mailbox. Its numeric prefix is the GitHub account ID, not
a key identifier.

Copy only the public key from the existing SSH Key item. Never put an SSH
private key, password, token, recovery value, or private repository detail in
`local.nix` or another Nix expression. Item IDs keep private item and vault
names out of the public repository.

Keep the file ignored and expose its absolute path to Nix:

```sh
export NIX_CONFIG_LOCAL="$PWD/local.nix"
```

Commands require `--impure` because a flake intentionally excludes ignored
files. Evaluation validates every required field and accepts only an Ed25519
public signing key.

Older host inputs and restored backups must have `git.signingKeyReference`
added before rebuilding. Preserve every existing field; do not replace the
host input with bootstrap placeholders. The reference contains only item
metadata, never the token or private key. Each rebuild saves the file to
that host's Secure Note automatically.

GitHub SSH fetches and pushes use the same key, read from Connect, through the
declarative Git transport. Register its public key for authentication on the
intended GitHub account as well as for signing. The transport accepts only
GitHub repository fetch/push commands, requires a trusted GitHub host key in
OpenSSH's known-hosts file, and disables desktop-agent and password fallback.
Other SSH Git hosts fail closed until a declarative transport is configured.
Ordinary SSH outside Git retains its existing configuration.

### Validate

Run the validation and non-activating build in
[`../operations/rebuild.md`](../operations/rebuild.md). For the human first-time
installation only, set `NIX_CONFIG_SETUP_BOOTSTRAP=1` during evaluation/build
to defer credential maintenance until sign-in. Never switch a generation
whose lock, format, checks, evaluation, and build have not succeeded and been
reviewed.

### First generation

**On the travel Mac, provision Connect before the first switch.** The launcher
needs its preissued certificate and key during activation. The managed
installer does this automatically. For manual recovery, use a private
`~/.config/op` directory (0700) with a `connect.env` file (0600) containing
`OP_CONNECT_HOST`, `OP_CONNECT_TOKEN` and `OP_CONNECT_PRIMARY_TUNNEL_ONLY=1`.
When the primary has no WARP tunnel route, also include
`OP_CONNECT_FALLBACK_HOST`, `OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_ID` and
`OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_SECRET` for the declared HTTPS replica.
Use one `KEY=value` per line. Keep credentials out of shell arguments.

Before the first nix-darwin generation, run the locked `darwin-rebuild` from an
export of the clean, pushed revision. The setup wizard builds this same export
before switching.

```sh
set -eo pipefail
revision=$(./scripts/require-pushed.sh "$PWD")
source_path=$(nix flake prefetch --json "git+file://$PWD?rev=$revision" |
  /usr/bin/plutil -extract storePath raw -o - -)
sudo env \
  NIX_CONFIG_LOCAL="$NIX_CONFIG_LOCAL" \
  NIX_CONFIG_REVISION="$revision" \
  NIX_CONFIG_SETUP_BOOTSTRAP=1 \
  NIX_CONFIG=$'extra-experimental-features = nix-command flakes\nmax-jobs = auto' \
  /nix/var/nix/profiles/default/bin/nix \
  run "path:$source_path#darwin-rebuild" -- \
  switch --impure --flake "path:$source_path#example-mac"
```

On a travel Mac, replace `#example-mac` with `#travel-mac`.

On the Studio, the wizard can provision Connect, or you can write
`~/.config/op/connect.env` after the first generation, mode 600, containing
`OP_CONNECT_HOST=<url>` and `OP_CONNECT_TOKEN=<token>`.
Replace any remaining Git/SSH placeholders in `local.nix`, remove the
install-only marker from the setup environment, and run the routine switch in the operations guide to apply the final identity. This distinction follows the
[official nix-darwin installation instructions](https://github.com/nix-darwin/nix-darwin#step-2-installing-nix-darwin).

### Git

1. Ensure the signing key's public half is registered on GitHub for both
   authentication and signing.
2. After activation, inspect the generated Git settings:

   ```sh
   git config --global --get-regexp '^(user|gpg|commit|tag)\.'
   ```

3. Create a local signed test commit before publishing anything.

### Connect access

No script or agent uses the 1Password desktop application, its SSH agent, the `op`
CLI, or a service account. The application is only for filling the owner's passwords
and passkeys. Every other read goes through the Connect server, and its token's
vault scope decides what this Mac can reach. Give the Connect token read access
to the vault holding the Git signing key and the vault holding the AWS profiles,
and **read and write** access to the infrastructure vault: it holds the network-share
password and the hosts' `local.nix` Secure Notes.

To enable a secondary Connect endpoint, set `onePassword.connectFallbackHost`
in `local.nix` to the HTTPS origin of a replica that accepts the same Connect
token and is protected by Cloudflare Access. Set
`onePassword.connectFallbackClientIdReference` and
`onePassword.connectFallbackClientSecretReference` to the `op://` references
for the Access service token. The Connect token needs read access to those
fields. Keep `onePassword.connectHost` set to the fleet's primary URL.
[Cloudflare Access service tokens](https://developers.cloudflare.com/cloudflare-one/access-controls/service-credentials/service-tokens/)

Managed enrollment seeds this cache on the travel Mac. When the primary is
reachable, Home Manager refreshes the replica URL and both Access fields
in the existing mode-600 Connect environment.
If a later refresh fails, activation warns and keeps the existing cache.
Removing all three settings clears the cached fallback.

Clients connect directly to both endpoints when the replica is configured.
They try the primary first with a two-second TCP connect timeout and retry
on the replica only if the primary connection cannot be established. The
replica receives the same Connect bearer token and both Cloudflare Access
headers. Any HTTP response from the primary is final, including an
authorization failure for a vault outside the token's scope.

### Network shares

`modules/home/network-shares.nix` mounts the declared SMB shares at login and
reconciles them on a timer. The password is never in this repository or in
`local.nix`: each mount reads `local.networkShares.passwordReference` through
Connect, so macOS has nothing to ask. A share that cannot be mounted is only
reported in `~/Library/Logs/mount-network-shares.log`. Leave the reference null to
use the password that Finder saved in the login Keychain instead; macOS can then
ask before it is used.

A Bonjour server name resolves only on the server's own network, so away from it
nothing is mounted. The travel Mac therefore always keeps downloads in its own
`~/Downloads`, whatever its `local.nix` says.

Commit and tag signing are mandatory and go through the declarative signer. It
fetches the key named by `git.signingKeyReference` (vault and item IDs, ending
in `/private key?ssh-format=openssh`) from Connect, checks it against
`git.signingKey`, signs through OpenSSH with no agent, and removes its private
temporary key file afterward. Verification uses OpenSSH without credentials.

### Manual checklist

After an automatic setup, a small window shows what is left of this and
[ticks each item by itself](../operations/apple-business.md#the-list-beside-the-apps).

- Complete the [Karabiner first run](../../modules/home/karabiner.md#first-run),
  then run `scripts/check-karabiner.sh` and confirm every line reports `ok`.
  Grant Accessibility to **Karabiner-Core-Service**, not to
  `Karabiner-Elements.app` — see the linked section for why that distinction
  matters.
- Complete the [LinearMouse first run](../../modules/home/mouse.md).
- Press **Restore** in Raycast, which opens last. It brings the Studio's
  hotkeys, settings and extensions ([how](../../modules/home/launchers.md)).
  Without Apple Business, finish Raycast's welcome screens and record
  Command-Space first.
- In T3 Code, allow local networks, which no profile can approve, and say yes when
  it asks to add the Studio ([how](../operations/t3-host.md#travel-mac-mini)). Sign in
  with the same T3 account as on the Studio and click **Continue**.
- Sign in to the 1Password app. It then fills passwords and passkeys in macOS, and
  the rebuild has turned Apple's own Passwords off for that. Without Apple Business,
  go to System Settings > General > AutoFill & Passwords yourself: turn **AutoFill
  Passwords and Passkeys** on, **Passwords** off and **Delete After Use** on.
- Allow Shottr to record the screen. No profile can approve that. Once the setup
  window is closed, System Settings opens on the page: turn on the switch. Shottr's
  welcome window can simply be closed.
  Without Apple Business, also turn on copying after a capture, and turn off showing
  it and telemetry in Shottr's settings.
- Allow FluidVoice to use the microphone. No profile can approve that either. Its
  window opens next: click **Set up** beside **Microphone**, then **Allow**.
  [Setup downloads](../../modules/home/fluidvoice-models.nix) Cohere Transcribe 2
  for English dictation and Fluid 1.1 Ripple for cleanup (about 2 GB together).
  If one is missing, log in again, or click **Download** or **Activate** beside it.
- Sign in to Claude, which T3 Code asks for, to your Apple Account with **Find My
  Mac** on, to Chrome and to ChatGPT.
- Allow **ChatGPT Computer Use** (also called **Codex Computer Use**) to record the
  screen. The main ChatGPT switch is separate. **Open** beside **Allow Computer Use**
  selects the helper in Finder and opens Screen Recording. If you have no checklist,
  add `~/Applications/ChatGPT Computer Use.app` in **System Settings → Privacy &
  Security → Screen & System Audio Recording**.
  ChatGPT turns on **Any App** by itself, and the rebuild turns on **Locked use**, which
  lets it use a Mac that is locked
  ([how](../../modules/darwin/computer-use.nix)). Both are in ChatGPT under
  **Settings → Computer Use**. **Open** leads there if one is off after recording is
  allowed.
  The apps in use here are on its **Always-allowed apps** list by themselves, so ChatGPT
  does not ask for each one, also in a chat without full access. Without enrollment
  such a chat asks once per app.

On a Mac enrolled in Apple Business, the **Local application permissions**
profile approves Karabiner's background items, driver extension and
Accessibility, and LinearMouse's Accessibility, so the checklist only
verifies. Without enrollment these are protected macOS controls that Nix
cannot approve: grant them by hand. TCC grants are per machine and need to
be made again after a fresh install.

Do not diagnose a keyboard problem by reading logs — run
`scripts/check-karabiner.sh`. It distinguishes a missing permission from an
unwritable configuration directory, which produce identical symptoms.

### Launch agents on an unattended Mac

On the Studio, [enroll through Apple Business](../operations/apple-business.md#studio-enrollment). The owner
signs in through Device Management. Apple Business (the MDM) sends the privacy profile.
On either Mac, run the jobs that need protected
resources before leaving it unattended. Without enrollment, approve access
to removable and network volumes for **nix-agent-launcher** when prompted.

Exercise camera, microphone, screen recording, input monitoring and
Automation workflows while someone can still respond to prompts. The
[PPPC payload](https://github.com/apple/device-management/blob/release/mdm/profiles/com.apple.TCC.configuration-profile-policy.yaml)
cannot grant the first four outright. Automation needs a specific receiver.

Home Manager jobs that start Nix store programs share this parent and its
permissions, including on-demand releases. The grants are one-time per
machine because the launcher's path and signing identity stay fixed across
rebuilds. Only root can replace the launcher. Its `root:staff` mode `0750`
allows every member of `staff` to run commands under this identity. Keep
untrusted accounts, including the CI runner, out of that group.
The Studio generates its launcher identity locally. The managed travel Mac restores
its own [preissued identity](../operations/apple-business.md#host-and-api-setup)
on first activation so that the profile can pin its certificate in advance.
Activation keeps the signing key in
`/private/var/lib/nix-agent/signing/identity.pem`. Keep that file private
and in place. Losing it changes the identity and requires new approvals.

Activation writes the signed launcher's requirement into
`/private/var/lib/nix-agent/signing/privacy.mobileconfig`. Review the
[clients and permissions](../operations/mdm.md) before enrolling. They
include **Full Disk Access** and **Accessibility** for the launcher and
the apps this repository installs.
