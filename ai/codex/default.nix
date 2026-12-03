{ pkgs }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  python = pkgs.python3.withPackages (pythonPackages: [ pythonPackages.tomlkit ]);

  managedPreferences = {
    # Re-asserted on every activation because something outside this repository
    # keeps resetting it. Reported 2026-08-27 as "defaults to medium after
    # every rebuild", against a stored `model_reasoning_effort = "xhigh"`.
    #
    # merge-config.py is NOT the cause, and that is established rather than
    # assumed: merge_table only adds or updates the keys declared here and has
    # no delete path, so an undeclared key is carried through untouched. The
    # value was simply never owned by anything, so nothing put it back once the
    # application changed it.
    #
    # What changes it is unproven. The candidate is the ChatGPT desktop app:
    # ../../modules/darwin/homebrew.nix upgrades its cask during activation,
    # which quits and replaces the application, and a build that does not
    # recognise a stored value would write its own default over it. Recorded as
    # a hypothesis; no activation has yet been observed changing the byte.
    #
    # Declaring it fixes the symptom whatever the mechanism turns out to be,
    # because activation now re-asserts the value after the upgrade that
    # disturbs it. If the desktop application still shows a lower effort after a
    # rebuild while this file reads "xhigh", the effort the UI uses is stored
    # somewhere other than config.toml and that is the next thing to find.
    #
    # "xhigh", by the owner's decision on 2026-10-03, replacing "ultra". The
    # ultra value (2026-08-30) only mirrored what the live file had been set
    # to; nobody chose it as the default. On gpt-6.1-sol, `codex debug models`
    # describes ultra as "Maximum reasoning with automatic task delegation",
    # meaning Codex starts its own helper agents unasked. That is not wanted
    # as everyday behavior.
    #
    # Effort is NOT independent of the model: cheaper models stop lower
    # (gpt-6-luna at max, gpt-5.5 at xhigh), and Codex rejects a stored effort
    # its model does not support. So the model is declared beside it, as the
    # owner's default, "Sol, extra high", moved from 6.1 to 6.2 on 2026-11-17 after a
    # review comparison the owner delegated. `codex debug models` lists xhigh
    # among gpt-6.2-sol's supported efforts.
    model = "gpt-6.2-sol";
    model_reasoning_effort = "xhigh";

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
