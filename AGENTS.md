# AGENTS.md: nix-config

This is a public, multi-host Nix configuration repository. It configures macOS
today and is structured so NixOS servers can be added later.

## Privacy: everything here is public

- Never commit personal usernames, email addresses, hostnames, tokens, SSH
  material, decrypted secrets, private prompts, chat histories or session data.
- Never write the name of a private repository, project or 1Password vault
  anywhere GitHub shows it: code, comments, docs examples, commit messages,
  branch and tag names, or pull request, issue and release text. Describe it
  generically ("the work monorepo"). Real values live in `local.nix` and are
  read at run time, the way `scripts/rebuild.sh` reads the backup vault.
- These checks enforce it, from a denylist that `scripts/check-private-names.sh`
  derives from `local.nix`:
  - the `pre-commit` hook checks staged files, and the `pre-push` hook checks
    added lines, commit messages, and branch and tag names;
  - `gh` is wrapped (`scripts/gh-private-names-guard.sh`) and refuses a
    matching write to a public repository before it posts.

  Install the hooks with `scripts/install-hooks.sh`, in a fresh clone before the
  first commit. It covers this repository and every checkout listed in
  `publicProjects`; `rebuild.sh` and `setup-mac.sh` run it too. Every repository
  not listed there is private, except this one (`projects.nixconfig`). Audit the
  whole tree with `scripts/check-private-names.sh --tree`.
- Keep machine identity in the ignored `local.nix`, and put only generic
  placeholders in `local.example.nix`. Load it only through an explicit
  `NIX_CONFIG_LOCAL` absolute path and `--impure`; never infer it or scan the
  home directory for it.
- Never put secret values in Nix expressions: evaluation can copy them into the
  world-readable Nix store. Store only secret names and runtime paths.

## Who owns what

Prefer small modules with explicit ownership boundaries. Nix owns desired
configuration; applications own mutable history, auth, caches and sessions.

- **Nix and Home Manager** own Zsh and its plugins, Git, portable CLIs, Herdr
  and Ghostty, the terminal Herdr runs in (`pkgs.ghostty-bin`, because
  `pkgs.ghostty` is Linux-only).
- **Homebrew** owns only declared native and vendor casks. A formula needs a
  documented nixpkgs incompatibility. Never declare the same executable through
  both.
- **Claude Code updates itself.** The binary is Anthropic's native install under
  `~/.local/share/claude`; every Nix-delivered or cask arrangement lagged behind
  releases. The launcher in `modules/home/development.nix` is the only provider
  of `bin/claude`: it bootstraps the native install from a hash-pinned seed when
  absent, `programs.claude-code` wraps it with `--plugin-dir`, and the managed
  settings declare `autoUpdatesChannel`. Do not move the binary into Nix or
  Homebrew, set `DISABLE_AUTOUPDATER`, add the separate `claude` desktop cask,
  or put `~/.local/bin` ahead of the Nix profile on PATH, which would bypass the
  plugin wrapping.
- **Google's `agy` updates itself too**, at `~/.local/bin/agy`, behind the
  launcher in `modules/home/ai/default.nix`. The `agy-update` launchd agent runs
  `agy update`, because T3 Code turns agy's background updater off in its own
  threads. Never set `AGY_CLI_DISABLE_AUTO_UPDATE` in that launcher or move agy
  into Nix.
- **ChatGPT.app**, which bundles the `codex` CLI, is a self-updating cask from
  the `homebrew-cask` input. Do not pin it or declare its Sparkle `SU*` user
  defaults: the app rewrites them on every launch. The launcher in
  `modules/home/development.nix`, which execs the app's bundled
  `Contents/Resources/codex-cli/bin/codex`, is the only provider of `bin/codex`,
  so never also install a Nix or Homebrew codex package.
- **Karabiner-Elements** exclusively owns keyboard remapping, and Raycast's
  native Hyper Key stays disabled. Manage the complete Karabiner config
  directory, never only a `karabiner.json` symlink.
- **LinearMouse** exclusively owns mouse behavior, through its documented JSON
  in Home Manager. Its Accessibility grant comes only from the MDM privacy
  profile; never automate TCC approval any other way.

## Activation safety

- Homebrew activation cleanup must remain `"uninstall"`. Never use `"zap"`, which can
  remove associated application data.
- Activation must fail on unmanaged-file collisions. Never silently overwrite, move
  or delete existing home-directory files.
- Activation runs on every rebuild, so an entry that restarts an application
  must first check that its input changed, with `cmp -s` against the desired
  file. `install` copies unconditionally and bumps mtime, and `launchctl
  kickstart -k` kills and restarts. State written through cfprefsd is flushed
  asynchronously and cannot be compared on disk: compare it through `defaults
  export` before the values are written, with `modules/home/defaults-changed.py`
  as `modules/home/mouse.nix` does.
- Do not install Nix or Homebrew, or alter this machine outside this repository.
  Activating a change you were asked to make is expected: it is how the change
  gets verified, so do not wait to be told.

## Making a change

1. Work on a branch; do not push directly to `main`.
2. Format with `nix fmt`. With `NIX_CONFIG_LOCAL` set, evaluate with
   `nix flake check --impure` and
   `nix eval --impure .#darwinConfigurations.<host>.system`, where `<host>` is
   `travel-mac` on the travel mini and `example-mac` otherwise.
3. Commit, and push with `git push -u origin <branch>`. If activation writes
   outside this Mac, such as deleting or registering something through a
   provider's API, get independent review **before activation**: an unreviewed
   branch once deleted GitHub runner registrations this way.
4. Inspect the activation diff, then run `./scripts/rebuild.sh` yourself from a
   clean checkout. It needs no terminal: it relies on the passwordless sudo that
   `modules/darwin/sudo.nix` declares, and stops when that is not in effect.
   Report that error; do not run sudo another way. Never assemble a
   `darwin-rebuild switch` command by hand.
5. Verify the observable behavior the change was for. Prefer the application's
   own source or stored state over what a setting's name suggests.
6. Open the PR, and merge after review and checks.

## Settings and comments

- Never hand-derive the stored form of a `targets.darwin.defaults` value that is
  not a plain boolean, string or integer. Set it once in the application's own
  UI, read it back with `plutil -p ~/Library/Preferences/<domain>.plist`, and
  declare exactly those bytes. Applications using the `Defaults` library store
  enums as JSON, so the correct value contains literal double quotes (see
  `modules/home/mouse.nix`). When an application's settings window disagrees
  with its plist, the value is stored in a form it cannot decode. The one other
  cause recorded here is an application relaunched before activation wrote its
  domain (`mouse.nix`, `restartLinearMouse`).
- A comment that names a root cause must carry the evidence that proves it: the
  source file, the log line, the stored bytes. Write anything unproven as a
  hypothesis; a confident wrong comment misdirects whoever debugs next.
