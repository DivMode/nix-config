# Rebuild and activation

## Routine change

`scripts/rebuild.sh` and `nixup` read the active flake host from
`/etc/nix-config/host`. If the file is absent, they default to `example-mac`
for older Studio generations. An explicit host in
`./scripts/rebuild.sh [--replace-live] [host]` or `HOST` for `nixup` takes
precedence over the file. A successful switch writes the selected host for
future runs. Use `travel-mac` in place of `example-mac` in the manual Nix
commands on the mini.

From the repository root with `NIX_CONFIG_LOCAL` set to the absolute ignored
`local.nix` path:

```sh
nix fmt
nix flake check --impure
nix eval --impure .#darwinConfigurations.example-mac.system
nix build --no-link --impure \
  .#darwinConfigurations.example-mac.system
```

Review the change and build result. Commit the intended files on a branch
and push with `git push -u origin <branch>`. If activation would write to a
provider's API, get independent review before activating. Run the rebuild
from the clean checkout.

```sh
./scripts/rebuild.sh
```

That is the activation path, for people and for agents alike. It sets
`NIX_CONFIG_LOCAL` and never asks for a password, so it also works from an
editor-hosted or automated shell that has no TTY. The sudoers entry in
`modules/darwin/sudo.nix` lets its `sudo -n` through. If that entry is not in
effect, the rebuild stops before it builds. It also installs the repository's
Git hooks before building.

No generation manages `/etc/sudo.conf`, and an assertion in the same module
keeps it that way: macOS stops an activation with a dialog when that file
changes. The first activation that drops the file from an older generation
removes its link, which can show that dialog one last time.

Rebuilds and `nixup` share a per-user lock covering pin changes, checks, build,
activation and verification. Rebuild refuses staged, unstaged or untracked
changes, except ignored files such as `local.nix`. It fetches origin and
requires a branch there to contain HEAD. A failed fetch stops the rebuild.
The build and switch use the same immutable export of that commit, and the
generation records its Git revision.

The checkout must contain `origin/main` and the live commit's changes. A
squash counts when GitHub associates the live commit with a PR merged into
main, even after Git prunes the branch commit. Without GitHub, the live
commit must be an ancestor or merge without changing the checkout. A
missing live revision produces a warning. For a deliberate rollback,
`--replace-live` skips only the live ancestry check. It still requires a
clean checkout, a pushed commit and current main. Unattended first setup
skips only the `origin/main` check: it must finish on the commit its first
switch made live.

Routine rebuilding never uses the `op` CLI, a service account or the desktop
application. Activation checks that the Connect environment
(`~/.config/op/connect.env`, mode 600) exists and fails loudly when it does not.

Home Manager launches store programs through
`/private/var/lib/nix-agent/nix-agent-launcher`. A rebuild keeps the
machine's signing identity and replaces the launcher only when its input
changes or the installed signature fails verification. Check the identity
with `codesign -d -r- /private/var/lib/nix-agent/nix-agent-launcher`.
The certificate leaf must stay the same. See the
[unattended Mac checklist](../setup/new-mac.md#launch-agents-on-an-unattended-mac)
for approvals and MDM delivery. Releases start only on a socket request
from the runner. There is no release timer.

After activation, the script saves `local.nix` through Connect in the vault
named by `onePassword.vault`. The Studio keeps the Secure Note
`nix-config local.nix`. The mini writes `nix-config local.nix (travel-mac)`.
The MacBook writes `nix-config local.nix (travel-macbook)`. Both travel Macs
build `travel-mac`. The rebuild checks the model against `laptop` before activation.
The flake rejects a file for a different host. A file without `host`
belongs to `example-mac`.

The script creates the note when missing, updates it when it
differs and reads it back to verify the exact text, waiting up to 60 seconds
for Connect to catch up. Connect cannot write Document items. A failure says
that activation succeeded but the backup is not current, and exits non-zero.

On the Studio, if `local.nix` declares `githubRunners`, the script runs
`nix-config-github-runners-check` for the native macOS slots. If it declares
`ciRunnerVms`, the script also runs `nix-config-ci-runner-vm-check` for the
Linux slots. The checks wait up to five minutes per supervisor for each
declared slot to have an owned just-in-time (JIT) runner online or busy.
Each declared slot counts once. The VM check attempts every declared VM.
A shortfall exits non-zero.

### Native macOS slots

Set `githubRunners.repository` and `githubRunners.count` in `local.nix` to
declare slots 1 through `count`. Activation installs daemons
`org.nixos.github-runner-mac-<slot>` up to the larger of `count` and eight.
Keeping eight daemons installed allows the configured count on this Mac to
drop while surplus jobs finish. Slot daemons run as `_github-runner` and
log to `/var/log/github-runners/mac-<slot>/launchd-{stdout,stderr}.log`.

The slot plists contain no Nix store paths, so changes to the runner closure
leave the daemons loaded during activation. A slot exits after its one-job
listener finishes, or while idle when the launcher changes. launchd restarts
the slot on the current generation. Installing the stable plists reloads the
previous definitions once.

The owner's launchd agent `org.nix-community.home.ci-runner-supervisor-mac`
uses the owner's `gh` login to create one-job registrations named
`mac-<slot>-jit<8 lowercase hex>` with `self-hosted`, `macOS` and `ARM64`.
It logs to `~/Library/Logs/ci-runner-supervisor-mac.log`. It publishes a JIT
config as a group-readable `jit` file in
`/var/lib/github-runner-image-slots/<slot>`. The slot daemon consumes the file
and passes the config to the listener in `ACTIONS_RUNNER_INPUT_JITCONFIG`.
The supervisor refills a declared slot after the listener exits. For a
surplus slot it retires idle JIT registrations and lets busy jobs finish.

Each slot is a sparse image,
`/Volumes/Data/github-runners/work-mac-<slot>.sparseimage`. Activation
creates it once, and it grows with use up to 64 GiB. Activation and the login
agent `org.nix-community.home.github-runner-storage` mount it at
`/Volumes/RunnerSlots/mac-<slot>` with ownership enabled, `nosuid` and
`nodev`. Only root can write `/Volumes/RunnerSlots`. The listener lists every
parent directory, so the mounts sit beside Data to keep the rest of the
external disk private. The images on Data hold all the job files. The agent
runs at login and on mount events, so Data can arrive late. Only activation
creates the images.

The agent mounts as root through the owner's passwordless sudo. It is not a
root daemon because macOS refuses a daemon the files on Data after a restart
(2026-12-30). Activation from T3 Code hid that, because T3 Code has the
permission. The agent uses the one of
[nix-agent-launcher](../setup/new-mac.md#launch-agents-on-an-unattended-mac).
So after a restart the runners come back once the owner's account is logged in.

Deleting a job frees space inside its image. Before mounting a slot with
at least 48 GiB allocated on Data, the storage job or activation compacts
an APFS clone with `hdiutil compact`. It needs 80 GiB free on Data for
working space. It replaces the original only if the copy shrank and the
original is still detached and unchanged. A failure leaves the original
available for mounting. Activation and the storage job take the same lock.
Neither detaches a running slot. A boot with several large slots can take
longer. See `~/Library/Logs/github-runner-storage.log` for compaction and mount
messages from the agent.

One diskimages-helper thread serves all I/O of an image, one synchronous read
or write at a time, so one image per slot keeps one slot's burst from
stalling the others. With all slots on one image, job reads averaged 8.4 ms
during a gate on 2026-12-20, against 0.14 ms for reads on Data on the same
disk. The kernel cannot attach an image stored on the external disk, and
macOS privacy protection refuses the slots on a plain APFS volume there.

The supervisor and the slot daemons only check storage and never mount it.
The slots get no additional access to the rest of Data. Activation and startup
require an external APFS mount at `/Volumes/Data` and check the image backing
each job volume.
The storage job attaches the images when Data mounts. If an attach fails,
launchd runs it again a minute later until every slot is mounted. One slot's
failure does not stop the others from mounting, and the supervisor needs only
the declared slots. Until then, launchd retries the runners on its own.

`/Volumes/RunnerSlots/mac-<slot>` is the slot's `HOME`, its `RUNNER_ROOT` and
the physical work folder its JIT config names, with the runner's `_temp` and
`_tool` directories. Bun clones its cache from `HOME` into `node_modules`
only within one volume. Process temporary files stay in the internal
`/private/tmp`: on an image, every database lane slowed past its limit. A step
that writes many short-lived files, such as a database test, can set `TMPDIR` to
`$CI_MEMORY_TMPDIR`: a folder in memory, `/Volumes/RunnerSlots/memory/mac-<slot>`,
empty at the start of each job, with 24 GiB for all slots together. The variable
is missing when the slot could not make that folder. The work path must contain no symlinks
because actions/checkout passes the job token to Git through
`includeIf.gitdir:`, which Git matches against the resolved path.

Switch while the slots are idle. The new launcher and JIT directory keep
pending configs from the previous supervisor out of the new slots.
Activation leaves the old data in place. After verifying the switch, the
old `mac-<slot>` and `_work/mac-<slot>` directories under
`/var/lib/github-runners` can be removed. So can the earlier shared image
`/Volumes/Data/github-runners/runner-jobs.sparseimage`, after detaching it
from `/Volumes/RunnerJobs`. Keep `/var/lib/github-runners` as the service
account's login home. Logs and JIT control files stay on the system disk.

### Linux VM slots

Declare each isolated OrbStack Ubuntu machine by instance name. Omit
`ciRunnerVms` or leave it empty to declare no Linux CI machines.

```nix
ciRunnerVms = {
  ci-repo-a = {
    repository = "owner/repo-a";
    labels = [ "mac-vm-a" ];
    runners = 3;
  };
  ci-repo-b = {
    repository = "owner/repo-b";
    labels = [ "mac-vm-b" ];
    cpus = 8;
    memory = "16GiB";
  };
};
```

Each entry defaults to `name = <instance name>`, `labels = [ "mac-vm" ]`, and
`runners = 1`. The optional `cpus` and `memory` set per-machine limits. Specify
at least 1 GiB of memory in whole `GiB` or `MiB`. Each omitted limit shares
OrbStack's global capacity for that resource.
`runners` must be a positive integer. All expanded runner names must be
distinct across entries. Instance names start with an alphanumeric character
and contain only alphanumeric characters, dots, underscores or hyphens.
The VM start agent, `org.nix-community.home.ci-runner-vm-<instance>`, logs to
`~/Library/Logs/ci-runner-vm-<instance>.log`. The runner supervisor,
`org.nix-community.home.ci-runner-supervisor-<instance>`, logs to
`~/Library/Logs/ci-runner-supervisor-<instance>.log`.

Each time the launchd agent starts, it checks isolation, applies changed
per-machine limits live, and provisions rootful Docker and the runner.
Activation sets OrbStack's global limits to the Mac's physical RAM and CPU
count. OrbStack releases unused memory back to macOS. If the global memory
limit changes, activation reports a pending OrbStack restart so active jobs
can finish.

With `runners = 3`, the example's first VM keeps three runner slots. Slot 1
uses `/opt/actions-runner` and `github-runner.service`. Subsequent slots use
`/opt/actions-runner-2`, `github-runner-2.service`, and so on. Each retains
its own work directory and caches. The slots share rootful Docker and the
VM's resource limits.

Home Manager waits for initial guest provisioning and installs slots 2 through
the declared count. The supervisor acts only while the VM is running and
reports the current provisioning stamp. It uses the owner's `gh` login to
create JIT registrations named `<name>-<slot>-jit<8 lowercase hex>`, with
`self-hosted`, `Linux`, `ARM64` and the entry's labels. It passes the config
over standard input. The runner reads it from a file under `/run` readable
only by the runner user (OrbStack disables systemd credentials in its
guests), and systemd removes the file when the unit stops. Each registration serves at most one job.
GitHub removes the registration after the job, and the supervisor refills the
slot once the runner exits.

The supervisor retires slots above a reduced count by deleting their idle
JIT registrations so the runners exit on their own. A busy registration stays
in place until its job finishes. Any unit, surplus or declared, that keeps
running while GitHub lists no owned registration for its slot can receive no
job, so the supervisor stops it; a declared slot is then refilled. This also
recovers a listener that outlives its registration (actions/runner#4617). The
supervisor removes a surplus directory once the unit has stopped and the slot
still has no owned registration.

Use `scripts/rebuild.sh`. On a guarded system it passes the link target
recorded just before the live ancestor check. The guard refuses a busy
activation lock or a changed target. The script invokes it as follows.

```sh
/usr/bin/sudo -n \
  --preserve-env=NIX_CONFIG_LOCAL,NIX_CONFIG_REVISION,NIX_CONFIG_UNATTENDED \
  /run/current-system/sw/bin/darwin-rebuild --expect-live "$live_system" switch --impure \
  --flake "path:${switchSource}#${host}" 9>&-
```

## After activating

Verify the observable behaviour in the application or its stored state.
Then open the PR and merge after review and checks. If a fix is needed,
commit and push it before rebuilding again.

Two failure modes have already cost hours here, both in `modules/home/mouse.nix`:

- **Activation ordering.** Entries declared `entryAfter [ "writeBoundary" ]` are
  unordered with respect to each other, including Home Manager's own
  `setDarwinDefaults`. An entry that restarts an application must depend on
  `setDarwinDefaults` by name, or it can relaunch the application before its
  preferences are written and leave a correct plist behind a stale process.
- **Assuming a setting means what it is called.** Check the application's
  source. LinearMouse's `whenAttentionNeeded`, for instance, means only that the
  battery indicator has a title — not that permissions or errors need attention.

## BareDeck delivery

The Studio runs `baredeck-deliver --apply` once for each GitHub
event that can move a release forward, never on a timer. DivMode/baredeck and
DivMode/homebrew-tap send their `workflow_run` webhooks to the
"BareDeck delivery" T3 Code webhook automation. It keeps completed runs
triggered by `push` or `workflow_dispatch`, coalesces a burst into one run,
and runs the command in its own T3 thread, which reports every result,
failures included: a finished CI, packaging, release or tap run that did
not succeed fails the command. A step that waits on GitHub (CI, packaging, the
release, the tap) resumes on that workflow's own completion event; T3
holds events that arrive while the Mac is asleep or offline. `baredeck-deliver
--check` reports the next step without acting.

The command needs the declared BareDeck and Nix checkouts, the repository
owner's GitHub CLI session and the configured Connect signer and transport.
Each run walks main's first-parent history in order. It finishes the previous
publication and installation before tagging the next commit. A failed build
blocks the queue until it succeeds. Delivered means the latest release is
installed and GitHub's main pins its tested tap revision; before installing,
the run fast-forwards the checkout's main to GitHub's, because activation
refuses a checkout behind it.

1. Successful BareDeck CI and packaging runs on main for that commit
   permit the run to sign and push the next version tag. A higher version
   in Cargo.toml takes precedence over the next patch. Existing tags stay
   in place, including when a release fails.
2. After the tag workflow succeeds the Mac dispatches the tap's existing
   workflow. If that run updates the tap, a second run tests the resulting
   revision. The hourly GitHub schedule remains available.
3. The run passes the tested revision to the normal update command.
   Under the rebuild lock it checks that only the tap pin moves in the lock.
   It builds an immutable export of main with the pin and any layout saved
   to `modules/home/baredeck.toml`. It commits and pushes both, then
   activates only if the pushed source matches that export. A private
   temporary copy of the host settings stays outside the store. The job
   checks the checkout and host settings again before activation and
   compares the settings again before backup. It verifies the installed
   version and lands the update through a pull request. Other pending
   changes fail delivery before it moves the checkout or queues a build,
   naming the blocking paths. A checkout on an unrelated branch fails it.
   After installing, the run checks once more and tags a commit that
   merged meanwhile, since no GitHub event follows an installation.
   The run creates `chore/baredeck-<tap revision>` before writing the
   lock. It can resume from the original lock, the exact tested lock or
   the signed pin commit on that branch, and reuse an open pull request.

Read the automation's T3 thread and the Actions run for the reported commit
or tag if a step fails. Fix the failing check before
retrying the failed job. A pre-existing local tag pointing to another
commit or a conflicting lock edit needs investigation before continuing.
The next invocation checks remote state again.

## Lock updates

`flake.lock` pins every declared input. `nix flake update` writes the
versions. BareDeck has a dedicated automatic update on the development
Mac. Other inputs move when you run the update command.

The command is `nixup`, a shell alias for `scripts/update.sh` that forwards
its arguments; an application name is accepted wherever it is clearer than
the flake input behind it, and an unknown name is refused with the list of
both.

```sh
nixup                  # every input and every pin, then build and activate
nixup codex            # ChatGPT/Codex: the cask definition, plus where the installed app stands
nixup baredeck         # only the DivMode Homebrew tap
nixup gcx              # gcx: the release tag in flake.nix and its download's hash
nixup kache            # kache: the release its Mac download comes from
nixup cli-proxy        # Studio only: CLIProxyAPI and CPA Manager Plus sources and dependency hashes
nixup homebrew-cask    # any flake input, by its name in flake.nix
nixup --dry-run        # move the versions and build, do not activate
```

One kind of thing lives outside what `nix flake update` can move, and the
script moves it on a full run or by name: any input pinned to a release tag in
`flake.nix` — currently gcx and kache — whose tag is rewritten to the latest GitHub
release and re-locked, with the hash of gcx's download in
`modules/home/gcx-pin.json` (`nixup gcx`). A bare `nixup` on the Studio therefore
moves everything this repository pins; nothing waits for a hand edit. On the
travel Mac it leaves out the CLI proxy and its Go, which that Mac doesn't build.

The Claude Code CLI is not moved by this script either: it is Anthropic's
self-updating native install behind a Nix launcher
(`modules/home/development.nix`), so it follows Anthropic's `latest` channel
in the background and `claude update` forces a check. `nixup claude` is
refused with that explanation.

ChatGPT.app, which carries the `codex` CLI, is not moved by this script at
all. It is a self-updating cask: Sparkle inside the app follows OpenAI's own
appcast, and the lock's cask definition only matters for a fresh install.
Every run prints the installed app and codex versions beside the lock's
definition and OpenAI's newest release; if the app is behind, launching it is
the update. Holding it at a version is not possible from this repository —
the app rewrites its Sparkle flags on every launch — which is why the earlier
pin was removed (see the `chatgpt` comment in `modules/darwin/homebrew.nix`).

The script prints which inputs moved, checks and builds, then commits and
pushes the bump to a branch. It activates that commit and runs the
post-activation checks before opening and merging a PR. A build failure or
`--dry-run` leaves the diff in the working tree. An activation failure leaves
the pushed branch available for inspection.

The equivalent by hand, if you want the steps separately:

```sh
git switch -c chore/update-inputs
nix flake update            # or: nix flake update <input> [<input>…]
nix flake check --impure
nix build --no-link --impure .#darwinConfigurations.example-mac.system
git commit -m "chore(flake): update inputs" -- flake.lock
git push -u origin chore/update-inputs
./scripts/rebuild.sh
```

Do not activate an unreviewed lock update.

### What a lock update does and does not reach

Three separate update channels feed this Mac, and only two are driven from here:

- **`nixpkgs`** — everything Nix and Home Manager install.
- **`homebrew-core` / `homebrew-cask`** — the cask *definitions*. These taps are
  flake inputs and `mutableTaps` is false, so `brew update` cannot move them;
  only a lock update can.
- **The applications' own updaters** — most declared casks carry Homebrew's
  `auto_updates` flag and update themselves entirely outside Nix. Two are
  deliberately not left to that: `karabiner-elements` is `greedy`, so a lock
  update does move it despite the flag, and `adobe-acrobat-pro` has its own
  updater disabled by `modules/darwin/adobe-updates.nix` while staying
  non-greedy, so nothing changes its version until someone asks for it.

Because `homebrew.onActivation.upgrade` is true, activation moves an installed
cask to whatever version the pinned tap defines. The cask that actually depends
on this is the one with no self-updater — currently `1password-cli` alone.
`claude-code` was in that list until it stopped being a cask; the CLI is now
Anthropic's self-updating native install, which no activation moves.

## Finished programs

A Mac downloads a program that a binary cache has, and builds the rest. The
caches are cache.nixos.org and those in `lib/binary-caches.nix`: numtide's, and
this repository's own at <https://divmode.github.io/nix-config>. After each
push to `main` and once a day, `.github/workflows/nix-cache.yml` runs on Linux
to verify the contents and signatures of every output of `lib/programs.nix`
and its dependencies. If anything is missing or verification fails, a GitHub
Mac builds the programs and replaces the site.

Add a program to `lib/programs.nix` when a new Mac would otherwise compile it.
Only include programs we may redistribute and that never read `local.nix`.

GitHub's `github-pages` environment holds the only copy of the signing key. To
replace it, run this and put the public half that it prints in
`lib/binary-caches.nix`:

```sh
key=$(nix key generate-secret --key-name nix-config-2)
printf '%s' "$key" | nix key convert-secret-to-public
printf '%s' "$key" | gh secret set NIX_CACHE_KEY --env github-pages
unset key
```

## Safety boundaries

- Homebrew reconciles declared casks with cleanup set to `"uninstall"`, never
  global `"zap"`.
- Home Manager fails on unmanaged-file collisions instead of overwriting them.
- macOS privacy approvals, account sign-ins, and application sessions remain
  interactive state.
