# Developer tools

`development.nix` is the canonical portable-tool declaration. Home Manager
installs stable CLI tools from locked Nix inputs; native/vendor macOS software
belongs to Homebrew.

## Claude Code

Anthropic's terminal CLI updates itself. The binary is Anthropic's native
install — versions under `~/.local/share/claude/versions`, reached through
`~/.local/bin/claude` — and its background updater follows the `latest`
channel, declared as `autoUpdatesChannel` in the managed settings. That is
application-owned state, like ChatGPT.app's Sparkle updates; `claude update`
forces a check.

What this module declares is the **launcher** that `claude` on PATH resolves
to. It runs the native install, and on a machine that has none it first
installs Anthropic's latest using a hash-pinned seed binary
(`claude-code-bootstrap.json`) — the same `claude install` step Anthropic's
install script performs, without piping an unpinned script into a shell. The
seed's version is irrelevant and nothing refreshes it. `modules/home/ai`
wraps the launcher with `--plugin-dir`, so plugins still come from the store;
`~/.local/bin` stays off PATH so nothing reaches the binary around that
wrapping.

It was a Nix package until 2026-09-18, and every form of that lagged: the
Homebrew cask by days (2026-08-13: 2.1.223 against 2.1.231), llm-agents'
packaging by hours-to-a-day, and this repository's own version pin by however
long since the last `nixup` (2026-09-17: 2.1.269 against 2.1.276). A store path
cannot update itself, so that package also had to disable Claude Code's
updater and its "update available" notice.

Exactly one thing provides `bin/claude`: this launcher, wrapped by
`modules/home/ai` with the plugin directories and installed by
`programs.claude-code`. `nixConfig.claudeCode.package` is the single source of it.

Runtime ownership is deliberately single-purpose:

- `mise` installs and selects Node. The machine fallback is Node 24; projects
  should commit exact versions and locks.
- `uv` installs Python interpreters and owns Python environments, dependencies,
  tools, and lockfiles. Python is not also selected by mise. The machine
  fallback is CPython 3.14 (`pythonDefault`, written to
  `~/.config/uv/.python-version`); `python3` and `python` on PATH are a launcher
  that runs the interpreter uv picks for the current directory, installing it
  on first use, and `pip3`/`pip` are that interpreter's pip, which refuses to
  install into it. uv is set to `only-managed`, so macOS's `/usr/bin/python3`
  (3.9) is never chosen. All of this lives in `python.nix`. uv's downloaded CPython builds run on macOS as-is; a
  future NixOS host would need `programs.nix-ld` for them.
- `rustup` owns Rust toolchains, targets, and components. Rust projects should
  commit `rust-toolchain.toml` when a specific toolchain is required. When a
  cache directory is configured, every `rustc` call goes through kache
  (`RUSTC_WRAPPER`, set in `caches.nix`), so separate target directories reuse
  each other's compiled dependencies; `KACHE_DISABLED=1` bypasses it for one
  command.
- `android.nix` owns the JDK (Temurin 25) and Android SDK (platform 36,
  build-tools 36.0.0) that a local Gradle build reads through `JAVA_HOME` and
  `ANDROID_HOME`/`ANDROID_SDK_ROOT`. Unlike the runtimes above, the SDK is a
  read-only store path, so the Android Gradle Plugin cannot download a missing
  component into it: a project that moves to a new compileSdk or build-tools
  fails naming the component, which is then added there. Its license acceptance
  and unfree allowance are in `../darwin/nix.nix`, scoped to the SDK components.

Language runtimes are mutable developer state downloaded on first use, not
during a Nix activation. mise trusts every project's configuration
(`trusted_config_paths = ["/"]`), so no checkout needs a `mise trust`.

Git is installed and configured through Home Manager. Its complete identity and
signing setup is documented in [`../../secrets/README.md`](../../secrets/README.md).
The standalone Home Manager CLI is disabled so `darwin-rebuild` remains the
single routine activation path.

## Codex

The Codex CLI is the copy ChatGPT.app bundles and updates with itself. This
module declares only the `codex` launcher on PATH, which execs
`/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex` and exits 127
with a message when the app is absent. Nothing pins a codex version, and the
launcher is the single provider of `bin/codex`.
