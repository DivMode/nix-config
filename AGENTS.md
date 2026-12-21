# AGENTS.md — nix-config

This is a public, multi-host Nix configuration repository. It configures macOS
today and is intentionally structured to add NixOS servers later.

## Safety rules

- Never commit personal usernames, email addresses, hostnames, tokens, SSH
  material, decrypted secrets, private prompts, chat histories, or session data.
- Never commit the name of a private repository, project, or 1Password vault —
  not in code, not in a comment, not in a docs example. Comments describe them
  generically ("the work monorepo"); values live in `local.nix` and are read at
  run time, the way `scripts/rebuild.sh` reads the backup vault. This rule is
  enforced, not trusted: `scripts/check-private-names.sh` derives a denylist
  from `local.nix` and a `pre-commit` hook blocks any commit that matches.
  Install it with `scripts/install-hooks.sh` (`rebuild.sh` and `setup-mac.sh`
  both do), and audit the whole tree with `--tree`. The hooks guard every
  public repository, not only this one: `local.nix` lists the others in
  `publicProjects`, and `install-hooks.sh` points each existing checkout's
  `core.hooksPath` at this repository's `scripts/hooks`. It exists because a
  2026-08-14 audit found seventeen occurrences already committed: a private
  monorepo named in nine comments across three modules and a research note, and
  a vault name hard-coded in six lines of two scripts.
- The same rule covers everything else GitHub shows: commit messages, branch
  and tag names, and pull request, issue, and release text. The `pre-push`
  hook checks the first three; `gh` itself is wrapped
  (`scripts/gh-private-names-guard.sh`), so a write aimed at any public
  repository is refused before it posts. The public repositories are this one —
  `local.nix` names its checkout as `projects.nixconfig` — and every project
  `local.nix` lists in `publicProjects`; every other is private, so nothing
  asks GitHub about visibility. A 2026-10-09 audit found
  private project names in six commit messages and nine pull requests, all of
  which the diff-only check had let through.
- Keep machine identity in the ignored `local.nix`; update
  `local.example.nix` only with generic placeholders.
- Load ignored identity metadata only through an explicit `NIX_CONFIG_LOCAL`
  absolute path and `--impure`; never infer or scan the home directory for it.
- Never put secret values in Nix expressions: evaluation can copy them into the
  world-readable Nix store. Store only secret names and runtime paths here.
- Homebrew activation cleanup must remain `"uninstall"` for strict desired-state
  reconciliation. Never use `"zap"`, which can remove associated application data.
- Activation must fail on unmanaged-file collisions. Do not silently overwrite,
  move, or delete existing home-directory files.
- Do not install Nix/Homebrew or alter the current machine outside this
  repository. Activating a change you were asked to make is not "altering the
  machine" — it is how the change gets verified, and it is expected. Do not wait
  to be told to activate.
- Prefer small modules with explicit ownership boundaries. Nix owns desired
  configuration; applications own mutable history, auth, caches, and sessions.
- Nix/Home Manager own Zsh, its plugins, Git, portable CLIs, and Herdr.
  Homebrew owns only declared native/vendor casks; formulae require a documented
  nixpkgs incompatibility. Never declare the same executable through both.
- Anthropic's Claude Code terminal CLI **updates itself**: the binary is
  Anthropic's native install under `~/.local/share/claude`, application-owned
  like ChatGPT.app's Sparkle updates, and nothing in this repository pins its
  version. Nix owns what surrounds it — `modules/home/development.nix` declares
  the launcher that `claude` on PATH resolves to (it bootstraps the native
  install from a hash-pinned seed when absent), `programs.claude-code` wraps
  that launcher with `--plugin-dir`, and `autoUpdatesChannel` is declared in
  the managed settings. Every Nix-delivered arrangement lagged — the
  `claude-code` Homebrew cask by days, llm-agents' automation by
  hours-to-a-day, this repository's own pin by however long since the last
  `nixup` — so do not move the binary back into Nix or Homebrew, never set
  `DISABLE_AUTOUPDATER`, and do not put `~/.local/bin` on the shell's PATH ahead of
  the Nix profile, which would bypass the plugin wrapping. Never add the separate `claude` desktop
  cask. Google's `agy` (Antigravity CLI) follows the same split: Google's
  native install at `~/.local/bin/agy`, updated in place by `agy update`
  (run by the `agy-update` launchd agent, since T3 Code switches agy's
  background updater off in its own threads), behind the launcher in
  `modules/home/ai/default.nix`. Never set `AGY_CLI_DISABLE_AUTO_UPDATE` there
  or move agy back into Nix. Ghostty is the terminal, installed by Home Manager from
  `pkgs.ghostty-bin` because `pkgs.ghostty` is Linux-only; Herdr runs inside it.
  cmux was the superseded terminal and was removed entirely on 2026-08-14.
- ChatGPT.app, which bundles the `codex` CLI, is a plain self-updating
  Homebrew cask from the `homebrew-cask` input; Sparkle inside the app keeps it
  current. Do not pin it and do not declare its Sparkle `SU*` user defaults:
  the app rewrites them on every launch (measured 2026-09-05), so a pin holds
  nothing. The reasoning is at the `chatgpt` entry in
  `modules/darwin/homebrew.nix`. `codex` reaches PATH through a launcher in
  `modules/home/development.nix` that execs the app's bundled
  `Contents/Resources/codex-cli/bin/codex`; that launcher is the only provider
  of `bin/codex`, so never also install a Nix or Homebrew codex package.
- Exactly one thing provides `bin/claude`: the launcher in `development.nix`,
  wrapped by `programs.claude-code` with the plugin directories.
- Karabiner-Elements exclusively owns keyboard remapping; Raycast's native Hyper
  Key stays disabled and LinearMouse exclusively owns mouse behavior. Home
  Manager owns LinearMouse's documented JSON. Its Accessibility grant comes
  only from the MDM privacy profile; never automate TCC approval any other way.
  Manage the complete Karabiner config directory, never only a
  `karabiner.json` symlink.
- Mac management and first setup follow
  [ADR 0002](docs/adr/0002-mac-management.md): the owner's requirements, the
  Apple facts behind them and every rejected approach. Read it before
  changing Apple Business, the bootstrap installer or the setup guides.

## Development

- Work on branches; do not push directly to `main`.
- Format with `nix fmt`.
- Evaluate with `nix flake check` and
  `nix eval .#darwinConfigurations.example-mac.system` before activation.
- Inspect activation diffs before switching a host.
- Activate with `./scripts/rebuild.sh`, and run it yourself rather than handing
  the command to the user. It sets `SUDO_ASKPASS` and uses `sudo -A`, so the
  password is collected in a native dialog and no controlling terminal is
  needed — that script exists precisely so an agent can activate. Do not
  assemble a `darwin-rebuild switch` command line by hand.
- Commit and push to a branch with `git push -u origin <branch>` before
  activation. Rebuild from a clean checkout, verify the result, then open
  the PR and merge after review and checks. If activation writes outside
  this Mac, such as deleting or registering something through a provider's
  API, get independent review **before activation**. On 2026-12-03 an
  unreviewed branch's activation deleted GitHub runner registrations.
- A change is not finished at activation. Verify the observable behaviour the
  change was for, and prefer the application's own source or stored state over
  assuming the setting means what its name suggests.
- Never hand-derive the stored form of a `targets.darwin.defaults` value that is
  not a plain boolean, string, or integer. Set it once in the application's own
  UI, read it back with `plutil -p ~/Library/Preferences/<domain>.plist`, and
  declare exactly those bytes. Applications using the `Defaults` library store
  enums as JSON, so the correct value contains literal double quotes — see
  `modules/home/mouse.nix`. When an application's settings window disagrees with
  what its plist plainly says, the value is stored in a form it cannot decode.
- A comment that names a root cause must carry the evidence that proves it: the
  source file, the log line, the stored bytes. Write anything unproven as a
  hypothesis. A confident, wrong root-cause comment is worse than none — one in
  `mouse.nix` misdirected a whole day's debugging on 2026-08-13.
- Activation runs on every rebuild, so an entry that restarts an application
  must first check whether its input actually changed. `install` copies
  unconditionally and bumps mtime; `launchctl kickstart -k` kills and restarts.
  Ungated, they disrupt applications during activations that have nothing to do
  with them. Gate on `cmp -s` against the desired file. The exception is state
  written through cfprefsd, whose flush is asynchronous and cannot be compared
  on disk — restart unconditionally there and say why.
