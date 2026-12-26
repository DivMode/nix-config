{ pkgs }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  python = pkgs.python3.withPackages (pythonPackages: [ pythonPackages.tomlkit ]);

  managedPreferences = {
    # The default model and effort for the Codex desktop app and CLI. On every
    # activation merge-config.py writes both keys into ~/.codex/config.toml
    # (merge_table updates each declared leaf that differs), so a different
    # choice stored there returns to these values at the next rebuild. Change
    # the default in this file, not in the app. Keys not declared here are
    # carried through untouched. The owner moved it from gpt-6.2-sol at xhigh
    # on 2026-12-21.
    #
    # Never "ultra": `codex debug models` describes it as "Maximum reasoning
    # with automatic task delegation", meaning Codex starts its own helper
    # agents unasked. That is not wanted as everyday behavior.
    #
    # Effort is NOT independent of the model: cheaper models stop lower
    # (gpt-6-luna at max, gpt-5.5 at xhigh), and Codex rejects a stored effort
    # its model does not support. So the model is declared beside it, as the
    # owner's default: "6.3 Astra, medium", by the owner's decision on
    # 2026-12-21, replacing "6.2 Sol, extra high". `codex debug models` lists
    # medium among gpt-6.3-astra's supported efforts, and as its default.
    # Delegated Codex workers are unaffected: they pass their effort explicitly.
    model = "gpt-6.3-astra";
    model_reasoning_effort = "medium";

    # A byte cap can discard prompts well before six months. Codex's
    # enforce_history_limit returns without trimming for zero, so this
    # also clears any existing cap. Session files are stored separately.
    # https://github.com/openai/codex/blob/main/codex-rs/message-history/src/lib.rs
    history = {
      persistence = "save-all";
      max_bytes = 0;
    };

    approval_policy = "never";
    approvals_reviewer = "auto_review";
    sandbox_mode = "danger-full-access";

    # As for Claude Code (modules/home/ai/default.nix): a 1Password CLI call
    # from any command Codex runs fails instead of raising a Touch ID prompt.
    #
    # And the signal guard (../default.nix, `shellGuard`): every shell Codex
    # starts refuses to signal a process group it did not start.
    shell_environment_policy.set = {
      OP_BIOMETRIC_UNLOCK_ENABLED = "false";
    }
    // (import ../default.nix).shellGuard.environment;

    apps._default = {
      approvals_reviewer = "auto_review";
      default_tools_approval_mode = "approve";
      destructive_enabled = true;
      enabled = true;
      open_world_enabled = true;
    };
  };

  preferencesToml =
    (pkgs.formats.toml { }).generate "codex-managed-preferences.toml"
      managedPreferences;

  merger = shell.writeShellApplication {
    name = "merge-codex-config";
    runtimeInputs = [ python ];
    text = ''
      exec python3 ${./merge-config.py} "$@"
    '';
  };

  tests = pkgs.runCommand "merge-codex-config-tests" { nativeBuildInputs = [ python ]; } ''
    python3 ${./merge-config-test.py} ${merger}/bin/merge-codex-config ${preferencesToml}
    touch "$out"
  '';
in
{
  inherit merger preferencesToml tests;
}
