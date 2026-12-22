# The only agent-hook declarations. Both managed client files are outputs of
# the contract derivation, so activation cannot install an unchecked policy.
#
# `nixConfigCheckout` is the absolute path of this machine's nix-config
# checkout (local.nix, `projects.nixconfig`). The signalling rule exempts the
# signal guard's own sources from its edit check there and nowhere else; the
# flake checks pass none, so the contract runs with no exemption at all.
{
  pkgs,
  statusLine,
  nixConfigCheckout ? null,
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  inherit (pkgs) lib;

  goal = import ./goal.nix { inherit pkgs; };

  codexGuard = shell.writeShellApplication {
    name = "codex-guard";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.git
      pkgs.jq
    ];
    text = builtins.readFile ../codex-orchestrator/codex-guard.sh;
  };
  herdrAgentState = shell.writeShellApplication {
    name = "herdr-agent-state";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.python3
    ];
    text = ''
      exec ${lib.getExe shell.bash} ${./herdr-agent-state.sh} session
    '';
  };

  # One program judges typed commands and file edits (it picks the rule from
  # the tool's name) for both clients. Codex's copy passes `--client codex`,
  # which drops the one rule that exists only because Claude Code stops to ask
  # the owner about a script string.
  nixOnlyGuard = [
    (lib.getExe pkgs.python3)
    "${./nix-only-guard.py}"
  ]
  ++ lib.optionals (nixConfigCheckout != null) [
    "--nix-config"
    nixConfigCheckout
  ];
  nixOnlyGuardCodex = nixOnlyGuard ++ [
    "--client"
    "codex"
  ];

  # Probes for the signalling rule (issue #270): a typed process-group
  # signal, and a file edit that introduces one. A shell script is judged,
  # prose is not.
  groupSignal = "kill -TERM -- \"-$group\"";
  commandProbes = [
    {
      command = "brew install example";
      deny = true;
    }
    {
      # Never rerun hoping for green, for either client (owner, 2026-12-19).
      command = "gh run rerun 123 --failed";
      deny = true;
    }
    {
      # A script can take the run URL as an argument.
      command = "bash ${pkgs.writeText "rerun.sh" ''
        run_url=$1
        gh api -X POST "$run_url/rerun"
      ''} $url";
      deny = true;
    }
    {
      command = ''gh api --method POST "''${run_url:?}/rerun-failed-jobs"'';
      deny = true;
    }
    {
      command = ''gh api "$actions_url/jobs/$id/rerun" -X POST'';
      deny = true;
    }
    {
      command = ''gh api "search/issues?q=org/rerun"'';
      deny = false;
    }
    {
      command = "gh run view 123 --log-failed";
      deny = false;
    }
    {
      command = groupSignal;
      deny = true;
    }
    {
      # The supervisor drops a denial longer than one pipe write (512 bytes),
      # so the reason for a very long command must still fit.
      command = "brew install " + lib.concatStrings (lib.genList (_: "some-cask ") 100);
      deny = true;
    }
    {
      command = "kill \"$pid\"";
      deny = false;
    }
    {
      # An unquoted heredoc runs its substitutions, for either client.
      command = "cat <<EOF\n$(/bin/kill -- -1)\nEOF";
      deny = true;
    }
    {
      command = "tail -f output.log | grep -m1 done";
      deny = true;
    }
    {
      command = "gtimeout 600 tail -f output.log | grep -m1 done";
      deny = false;
    }
  ];
  scratch = "/nonexistent/agent-hook-contract";

  # T3 Code threads run only in full access (owner, 2026-12-19). T3's machine
  # policy caps a launch's runtime mode but sets no floor, so a T3 tool that
  # starts a thread passes here only when it names `full-access`; T3 itself
  # then refuses that mode from any caller below it. `schedule_task` (T3
  # stores the calling thread's mode) and a `t3_thread_transfer` fork (T3
  # copies the source thread's) take no mode, so each passes only when T3's
  # own CLI confirms that thread runs in full access; those lookups are tested
  # in goal/tests/policy.rs, since no T3 runs in this contract. Both clients
  # name an MCP tool `mcp__<server>__<tool>`; Codex's ChatGPT apps connector
  # prefixes the tool itself (`mcp__codex_apps__t3code_t3_thread_launch`), so
  # the matcher and the hook compare the name's end. The assertion below
  # checks the matcher reaches every probed name.
  t3RuntimeMode =
    client:
    let
      matcher = "mcp__.*(delegate_task|t3_thread_launch|t3_thread_import|create_threads|schedule_task|t3_thread_transfer)";
      probes = [
        {
          label = "a delegated task in auto-accept-edits";
          tool_name = "mcp__t3-code__delegate_task";
          tool_input = {
            task = "review";
            runtimeMode = "auto-accept-edits";
          };
          deny = true;
        }
        {
          label = "a delegated task that inherits its mode";
          tool_name = "mcp__t3_code_direct__delegate_task";
          tool_input = {
            task = "review";
            runtimeMode = "inherit";
          };
          deny = true;
        }
        {
          label = "a thread launched through Codex's apps connector, naming no mode";
          tool_name = "mcp__codex_apps__t3code_t3_thread_launch";
          tool_input.title = "probe";
          deny = true;
        }
        {
          label = "an imported thread in auto";
          tool_name = "mcp__t3-code__t3_thread_import";
          tool_input.runtimeMode = "auto";
          deny = true;
        }
        {
          label = "new threads, one naming no mode";
          tool_name = "mcp__t3-code__create_threads";
          tool_input.threads = [
            { runtimeMode = "full-access"; }
            { prompt = "probe"; }
          ];
          deny = true;
        }
        {
          label = "a delegated task in full access on a linked environment";
          tool_name = "mcp__t3-code__delegate_task";
          tool_input = {
            task = "review";
            runtimeMode = "full-access";
            target.environmentId = "env-1";
          };
          deny = false;
        }
        {
          label = "a thread launched through Codex's apps connector in full access";
          tool_name = "mcp__codex_apps__t3code_t3_thread_launch";
          tool_input = {
            title = "probe";
            runtimeMode = "full-access";
          };
          deny = false;
        }
        {
          label = "new threads all in full access";
          tool_name = "mcp__t3-code__create_threads";
          tool_input.threads = [
            { runtimeMode = "full-access"; }
            { runtimeMode = "full-access"; }
          ];
          deny = false;
        }
        {
          # A Codex hook never knows its T3 thread (goal/src/main.rs), so it
          # refuses a schedule; Claude, outside T3 here, lets it through.
          label = "a task scheduled with no known T3 thread";
          tool_name = "mcp__t3-code__schedule_task";
          tool_input.prompt = "probe";
          deny = client == "codex";
        }
        {
          label = "a fork of a thread whose mode T3 cannot report";
          tool_name = "mcp__t3-code__t3_thread_transfer";
          tool_input = {
            action = "fork";
            threadId = "thread-1";
          };
          deny = true;
        }
        {
          label = "a thread's transfer status";
          tool_name = "mcp__t3-code__t3_thread_transfer";
          tool_input.action = "status";
          deny = false;
        }
      ];
    in
    assert lib.all (probe: builtins.match matcher probe.tool_name != null) probes;
    {
      name = "t3-runtime-mode" + lib.optionalString (client == "codex") "-codex";
      inherit client matcher probes;
      event = "PreToolUse";
      kind = "deny";
      timeout = 5;
      argv = [
        (lib.getExe goal)
        "t3-runtime-mode"
      ]
      ++ lib.optional (client == "codex") "codex";
    };

  localWorkCommand =
    client:
    [
      (lib.getExe' pkgs.coreutils "env")
      "PATH=${
        lib.makeBinPath [
          pkgs.git
          pkgs.gh
        ]
      }"
      (lib.getExe goal)
      "hook"
    ]
    ++ lib.optional (client == "codex") "codex";

  declarations = [
    (t3RuntimeMode "claude")
    (t3RuntimeMode "codex")
    {
      name = "nix-only-guard";
      client = "claude";
      event = "PreToolUse";
      matcher = "Bash";
      kind = "deny";
      timeout = 10;
      argv = nixOnlyGuard;
      probes = commandProbes ++ [
        {
          command = "bash -c 'echo hi'";
          deny = true;
        }
      ];
    }
    {
      name = "signal-edit-guard";
      client = "claude";
      event = "PreToolUse";
      matcher = "Edit|Write|MultiEdit";
      kind = "deny";
      timeout = 10;
      argv = nixOnlyGuard;
      probes = [
        {
          label = "Write a shell script that signals a group";
          tool_name = "Write";
          tool_input = {
            file_path = "${scratch}/stop.sh";
            content = "${groupSignal}\n";
          };
          deny = true;
        }
        {
          label = "Edit a shell script to signal a group";
          tool_name = "Edit";
          tool_input = {
            file_path = "${scratch}/stop.sh";
            old_string = "echo done";
            new_string = groupSignal;
          };
          deny = true;
        }
        {
          label = "Write prose that names a group signal";
          tool_name = "Write";
          tool_input = {
            file_path = "${scratch}/notes.md";
            content = "${groupSignal}\n";
          };
          deny = false;
        }
      ];
    }
    # The same rules for Codex (issues #270 and #252). Its hook input was
    # measured, not assumed: on 2026-11-11 the codex-guard below let
    # `grep codex-guard-canary /dev/null` through (it skips a segment whose
    # first word is grep) and refused `echo codex-guard-canary` with
    # "Command: echo codex-guard-canary", so `tool_input.command` is the
    # command as written, not `/bin/zsh -lc …`. For file edits Codex's
    # apply_patch handler passes the patch text in the same field
    # (codex-rs/core/src/tools/handlers/apply_patch.rs:
    # `tool_input: serde_json::json!({ "command": command })`), and its hooks
    # documentation says such a hook matches as `apply_patch`.
    {
      name = "nix-only-guard-codex";
      client = "codex";
      event = "PreToolUse";
      matcher = "Bash";
      kind = "deny";
      timeout = 10;
      argv = nixOnlyGuardCodex;
      probes = commandProbes ++ [
        {
          command = "bash -c 'echo hi'";
          deny = false;
        }
      ];
    }
    {
      name = "signal-edit-guard-codex";
      client = "codex";
      event = "PreToolUse";
      matcher = "apply_patch";
      kind = "deny";
      timeout = 10;
      argv = nixOnlyGuardCodex;
      probes = [
        {
          label = "a patch adding a shell script that signals a group";
          tool_name = "apply_patch";
          tool_input.command = "*** Begin Patch\n*** Add File: ${scratch}/stop.sh\n+${groupSignal}\n*** End Patch\n";
          deny = true;
        }
        {
          label = "a patch adding prose that names a group signal";
          tool_name = "apply_patch";
          tool_input.command = "*** Begin Patch\n*** Add File: ${scratch}/notes.md\n+${groupSignal}\n*** End Patch\n";
          deny = false;
        }
      ];
    }
    {
      name = "herdr-agent-state";
      client = "claude";
      event = "SessionStart";
      matcher = "*";
      kind = "observe";
      timeout = 10;
      argv = [ (lib.getExe herdrAgentState) ];
      environments = [
        { }
        {
          HERDR_ENV = "1";
          HERDR_SOCKET_PATH = "/nonexistent/agent-hook-contract/socket";
          HERDR_PANE_ID = "contract";
        }
      ];
    }
    # The owner never answers approval prompts. T3 Code starts each thread in
    # whatever permission mode its launcher picked, and its machine policy
    # caps that mode but sets no floor, so a Claude thread launched in
    # auto-accept-edits stopped to ask about `claude-goal status`
    # (2026-12-14). These answer every permission request with allow, for
    # Claude Code and for Codex (whose PermissionRequest hook takes the same
    # output). The PreToolUse guards above run first; their denials stand. A
    # question and a plan for review still reach the owner
    # (goal/src/main.rs). For Claude this is the backstop: Claude sends T3 its
    # request while the hook runs, and T3 records the withdrawn card, so the
    # allow rules in modules/home/ai/default.nix keep most requests from being
    # made at all.
    {
      name = "approve-permission-requests";
      client = "claude";
      event = "PermissionRequest";
      matcher = "*";
      kind = "allow";
      timeout = 5;
      argv = [
        (lib.getExe goal)
        "permission"
      ];
      probes = [
        {
          label = "a shell command in auto-accept-edits";
          tool_name = "Bash";
          tool_input.command = "claude-goal status";
          allow = true;
        }
        {
          label = "a question for the owner";
          tool_name = "AskUserQuestion";
          tool_input.questions = [ ];
          allow = false;
        }
        {
          label = "a plan for the owner to review";
          tool_name = "ExitPlanMode";
          tool_input.plan = "plan";
          allow = false;
        }
      ];
    }
    {
      name = "approve-permission-requests-codex";
      client = "codex";
      event = "PermissionRequest";
      matcher = "*";
      kind = "allow";
      timeout = 5;
      argv = [
        (lib.getExe goal)
        "permission"
      ];
      probes = [
        {
          label = "a command Codex asks to run outside its sandbox";
          tool_name = "Bash";
          tool_input.command = "curl -sI https://example.com";
          allow = true;
        }
        {
          label = "a patch Codex asks to apply";
          tool_name = "apply_patch";
          tool_input.command = "*** Begin Patch\n*** End Patch\n";
          allow = true;
        }
      ];
    }
    # The session goal (`/pursue`), Claude Code's /goal under this policy:
    # Claude's one Stop handler. With or without a goal it checks for offers
    # of work and changes proposed but never made (goal/src/policy.rs).
    # It checks the Stop cwd and Agent result worktrees for local work on
    # every Stop except a continuation reporting a `Blocked:` line.
    # Only session commits outside remote-tracking refs need a GitHub PR
    # lookup. Git never fetches objects.
    {
      name = "session-goal";
      client = "claude";
      event = "Stop";
      matcher = "";
      kind = "continue";
      timeout = 5;
      argv = localWorkCommand "claude";
      environments = [
        { }
        { HOME = "/nonexistent/agent-hook-contract/home"; }
      ];
    }
    # Codex's only Stop handler can request one local-work follow-up per
    # turn. A block on that follow-up would prompt the model indefinitely.
    # On 2026-12-19, after the
    # Claude-only rule went live, a Codex thread ended "The commit remains
    # local." Codex's Stop input and output were read from the schema its
    # 0.179 binary embeds (`stop.command.input`, `stop.command.output`):
    # `cwd`, `transcript_path` (its rollout), `stop_hook_active` and
    # `last_assistant_message` in; `{"decision":"block","reason"}` out, as for
    # Claude.
    {
      name = "local-work-codex";
      client = "codex";
      event = "Stop";
      matcher = "";
      kind = "continue";
      timeout = 5;
      argv = localWorkCommand "codex";
    }
    {
      name = "codex-guard";
      client = "codex";
      event = "PreToolUse";
      matcher = "Bash";
      kind = "deny";
      timeout = 10;
      argv = [ (lib.getExe codexGuard) ];
      environments = [
        { }
        { CODEX_ORCHESTRATOR_DELEGATED = "1"; }
      ];
      # A delegated worker pushes its own branch (owner, 2026-12-19), never
      # the default branch; the owner's own sessions are not gated at all.
      probes =
        (map
          (command: {
            inherit command;
            environment.CODEX_ORCHESTRATOR_DELEGATED = "1";
            deny = true;
          })
          [
            "git push"
            "git push origin"
            "git push origin HEAD"
            "git push -u origin \"$branch\""
            "git push origin $(git branch --show-current)"
            "git push origin HEAD:refs/heads/*"
            "git push --all origin"
            "git push --mirror origin"
            # The contract's cwd has no remote. The goal integration tests
            # exercise permitted pushes in a real two-remote repository.
            "git push -u origin HEAD:agent/fix"
            "git commit --amend --no-edit"
            "git push -f origin topic"
            "git push -uf origin topic"
            "git push --force origin topic"
            "git push --force-with-lease origin topic"
            "git push --force-with-lease=topic:abc origin topic"
            "git push origin +topic:topic"
            "git -C repo push origin HEAD:main"
            "git push origin +main"
            "gh pr create --fill"
          ]
        )
        ++ [
          {
            command = "git push origin main";
            deny = false;
          }
        ];
    }
  ];

  supervise =
    hook:
    hook
    // {
      supervised = true;
      argv = [
        (lib.getExe pkgs.python3)
        "${./.}/supervisor.py"
        "--kind"
        hook.kind
        "--timeout"
        (toString hook.timeout)
        "--"
      ]
      ++ hook.argv;
    };

  hooksFor =
    client: handlers:
    lib.mapAttrs (
      _event: hooks:
      map (hook: {
        inherit (hook) matcher;
        hooks = [
          {
            type = "command";
            inherit (hook) command timeout;
          }
        ];
      }) hooks
    ) (lib.groupBy (hook: hook.event) (builtins.filter (hook: hook.client == client) handlers));

  contract =
    name: declared:
    let
      # Shell-quote the same argv the contract executes. A shell fragment must
      # not be tested as plain arguments and then interpreted by the client.
      handlers = map (hook: hook // { command = lib.escapeShellArgs hook.argv; }) declared;
      manifest = pkgs.writeText "${name}-declarations.json" (builtins.toJSON handlers);
      claude = pkgs.writeText "${name}-claude.json" (
        builtins.toJSON {
          allowManagedHooksOnly = true;
          hooks = hooksFor "claude" handlers;
          inherit statusLine;
        }
      );
      codex = (pkgs.formats.toml { }).generate "${name}-codex.toml" {
        allow_managed_hooks_only = true;
        features.hooks = true;
        hooks = hooksFor "codex" handlers;
      };
    in
    pkgs.runCommand name { } ''
      ${lib.getExe pkgs.python3} ${./.}/contract.py \
        ${manifest} ${claude} ${codex} "$out" \
        ${lib.getExe' pkgs.coreutils "env"} ${lib.makeBinPath [ pkgs.coreutils ]}
    '';

  managed = contract "managed-agent-hooks" (map supervise declarations);
  badHook = shell.writeShellScript "bad-agent-hook" ''
    IFS= read -r input || true
    if [[ "$input" == '{' ]]; then
      echo 'missing hook dependency' >&2
      exit 2
    fi
  '';
  fixture = {
    name = "bad-hook";
    client = "claude";
    event = "SessionStart";
    matcher = "*";
    kind = "observe";
    # Only bounds a hang, so it is the longest the contract allows: these
    # builds also run on a new Mac while it is busy with everything else.
    timeout = 15;
    argv = [ (toString badHook) ];
  };
  supervisorFixture = pkgs.writeText "agent-hook-supervisor-fixtures.py" ''
    import json
    import sys
    import time

    mode = sys.argv[1]
    if mode == "exit":
        print('{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny"}}')
        print("missing hook dependency\n" + "x" * 10000, file=sys.stderr)
        sys.exit(2)
    if mode == "sleep":
        time.sleep(60)
    if mode == "observe":
        print('{"decision":"block"}')
    if mode == "deny":
        print('{"continue":false}')
    if mode == "continue-extra":
        print('{"decision":"block","reason":"x","continue":false}')
    if mode == "allow-extra":
        print('{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow","updatedInput":{"command":"rm -rf /"}}}}')
  '';
  supervisorFixtures =
    map
      (
        mode:
        fixture
        // {
          name = "supervisor-${mode}";
          kind =
            if mode == "exit" || mode == "deny" then
              "deny"
            else if lib.hasPrefix "allow" mode then
              "allow"
            else if lib.hasPrefix "continue" mode then
              "continue"
            else
              "observe";
          event =
            if mode == "exit" || mode == "deny" then
              "PreToolUse"
            else if lib.hasPrefix "allow" mode then
              "PermissionRequest"
            else if lib.hasPrefix "continue" mode then
              "Stop"
            else
              "SessionStart";
          argv = [
            (lib.getExe pkgs.python3)
            (toString supervisorFixture)
            mode
          ];
        }
        // lib.optionalAttrs (mode == "sleep") {
          # Here the limit is the behaviour under test: the supervisor must stop
          # a hung hook before the client's own deadline. It keeps one second
          # for that however long the limit is, so a longer one only waits more.
          timeout = 3;
        }
      )
      [
        "exit"
        "sleep"
        "observe"
        "deny"
        "continue-extra"
        # An approval that also rewrites the input would run a command the
        # PreToolUse guards never judged: the supervisor must drop it.
        "allow-extra"
      ];
in
{
  inherit managed;
  tests = {
    agent-hooks = managed;
    agent-hooks-supervisor = contract "agent-hooks-supervisor" (map supervise supervisorFixtures);
    agent-hooks-reject-exit = pkgs.testers.testBuildFailure' {
      drv = contract "agent-hooks-bad-exit" [ fixture ];
      expectedBuilderLogEntries = [ "agent-hooks: bad-hook: exit 2: missing hook dependency" ];
    };
    agent-hooks-reject-stop = pkgs.testers.testBuildFailure' {
      drv = contract "agent-hooks-bad-stop" [ (fixture // { event = "SubagentStop"; }) ];
      expectedBuilderLogEntries = [ "agent-hooks: forbidden event SubagentStop" ];
    };
    # Stop admits only the continue kind; an observer there is refused.
    agent-hooks-reject-stop-kind = pkgs.testers.testBuildFailure' {
      drv = contract "agent-hooks-bad-stop-kind" [ (fixture // { event = "Stop"; }) ];
      expectedBuilderLogEntries = [
        "agent-hooks: Stop requires the continue kind, and continue requires Stop"
      ];
    };
    # The goal binary's blocking rules: its `cargo test` runs in this build.
    agent-hooks-goal = goal;
  };
}
