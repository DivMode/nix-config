# nix-config

The configuration of all my Macs, with nix-darwin and Home Manager:
`example-mac` is the Mac Studio, `travel-mac` the Mac mini and MacBook. This repository is
public. `docs/` explains the design, and a comment beside each unusual setting
explains why it is there. Read that comment before you change the setting.

## Never publish anything private

- No personal names, email addresses, hostnames, tokens, keys, prompts or
  session data. No name of a private repository, project or 1Password vault,
  in code, commits, branches, pull requests or issues. Write "the work monorepo".
- Those values live in the ignored `local.nix`, which is read only through
  `NIX_CONFIG_LOCAL` and `--impure`. `local.example.nix` has placeholders.
- Nothing secret in a Nix expression: evaluation copies it to a store anyone on
  the Mac can read. Declare only secret names and runtime paths.
- In a fresh clone run `scripts/install-hooks.sh` before you commit. Audit
  everything with `scripts/check-private-names.sh --tree`.

## What owns what

- Nix owns settings and command line tools, Homebrew only the declared apps.
  Never declare one program in both.
- Applications own their logins, history and caches. Leave those alone.
- Claude Code, `agy`, and ChatGPT with its `codex` update themselves. Don't pin
  them, package them here or turn their updater off. `claude` and `codex` on PATH
  are launchers in `modules/home/development.nix`.
- Homebrew cleanup stays `"uninstall"`, never `"zap"`, which deletes app data.
- Activation must fail when it meets a file it does not manage. Never overwrite,
  move or delete one to get past that.
- Privacy approvals such as Accessibility come only from the MDM profile.
- Global agent instructions are `ai/global-AGENTS.md`. Keep them short.

## Helping me set up a Mac

When I ask anything about setting up a Mac, even about one button, read
[docs/setup/abm.md](docs/setup/abm.md) before you answer. Give me the rest of the
part I am in, one action per line. Say what not to do before the step where I could
do it. Until I have clicked Enroll, every answer includes this:

> After **Mac Added**, stop. On your iPhone, assign the Mac and put it on the list.
> Then, on the Mac, click **Enroll** before you create an account.

## Making a change

1. Work on a branch in a worktree. Format with `nix fmt`. Then check it with the
   main checkout's `local.nix` (on the mini or MacBook, evaluate `travel-mac`):

   ```sh
   export NIX_CONFIG_LOCAL=/Volumes/Data/Developer/nix-config/local.nix
   membrake exec --label "nix-config: check" -- nix flake check --impure
   nix eval --raw --impure .#darwinConfigurations.example-mac.system
   ```

2. Push, then activate from the clean checkout with `./scripts/rebuild.sh`. Run
   it yourself; never type out a `darwin-rebuild` command. If activation changes
   something outside this Mac, such as a provider's API, get the review first: an
   unreviewed activation once deleted GitHub's runner registrations.
3. Check that the setting does what it was for, on the Mac. Then open the PR and
   merge it after review.

Two traps:

- **App preferences.** For anything but a plain boolean, string or number, set it
  once in the app, read it back with `plutil -p`, and declare those exact bytes.
  If an app's window disagrees with its plist, the stored form is one it cannot
  read.
- **Activation runs on every rebuild.** Restart an app only when its settings
  changed. Compare files with `cmp -s`, and preferences with
  `modules/home/defaults-changed.py`, as `modules/home/mouse.nix` does.

A comment that names a cause carries its evidence, or says it is a guess.
