{ pkgs }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  python = pkgs.python3.withPackages (pythonPackages: [ pythonPackages.tomlkit ]);
  ai = import ../default.nix;

  managedPreferences = {
    # merge-config.py restores these defaults on activation. Keep them together
    # because supported efforts and tiers depend on the model (codex debug models).
    inherit (ai.codexDefaults) model;
    model_reasoning_effort = ai.codexDefaults.reasoningEffort;
    service_tier = ai.codexDefaults.serviceTier;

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
    // ai.shellGuard.environment;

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
