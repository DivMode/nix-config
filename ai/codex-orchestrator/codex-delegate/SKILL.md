---
name: codex-delegate
description: Delegate to Codex through T3 Code or the guarded CLI, and by default for delegated work and independent reviews outside T3 Code. Fast requires an explicit request.
---

# Delegate work to Codex

Outside T3 Code, use Codex for delegated implementation, including generic requests for
"sub-agents". In T3 Code the default worker is Claude Opus 5.6: use Codex there only when the
owner names it or the provider before it is out of usage.
Follow the user's latest choice for the work they name. For Claude workers use `opus-delegate`,
for Gemini 4 Neon use `neon-delegate`. A named implementation worker does not select the reviewer.
Use the active client's own tools. If the selected provider is out of usage, or it, its effort or its tier is
unavailable, send the same brief at once to the next one and never stop the piece for it. Work in
T3: Opus, Astra `xhigh`, Neon; outside T3: Astra, Opus, Neon. Reviews: Neon, Astra `high`, Opus,
starting from Astra outside T3.
Start at standard speed. Only an explicit Fast request enables Fast for the rest of this
session until the user turns it off. Apply the current choice to every launch, resume and review.
Leave interactive preferences alone.

## In T3 Code

Call `orchestrator_capabilities` before the first `delegate_task` in the thread. Confirm the
provider, model and selected options. Unless the owner overrides it, the Codex worker target is
`target: { providerInstanceId: "codex", model: "gpt-6.3-astra", options: { reasoningEffort: "xhigh", serviceTier: "default" } }`.
A usage limit or an unavailable option moves the
brief on as above. Report a guard denial or a model mismatch and stop that piece; never bypass a guard.
Use [assignment.md](assignment.md) for the brief, including the repository rules,
scope, checks, the pushed branch it must leave, and the prohibition on pull requests, merges or deploys.
T3 creates a writing child's worktree with `isolation: "worktree"` from the parent commit.
Uncommitted edits stay out. Review with Gemini 4 Neon `high` unless
the owner names another reviewer. For each independent review start a new `delegate_task` with
`role: "review"`, a read-only brief and the original requirement and actual final diff, including
untracked files. Use shared isolation to inspect the original working tree when needed.
Follow T3's returned `next` and verify the worktree, scope, HEAD, diff and checks yourself.
The CLI guard and journal below apply only to the CLI route. Do not launch a CLI worker in T3.

## In Claude Code outside T3

The remainder of this skill applies only outside T3. Use only GPT-6.3 Astra
(`gpt-6.3-astra`) for Codex. Choose `medium` only for simple, well-specified, low-risk
work. Default to `high` for everything else and always use `high` for reviews.
A usage limit or an unavailable option moves the brief on at once as above (from Astra, next
is Opus through `opus-delegate`). Never stop or wait for the reset.

This policy takes precedence over the plugin's `workflow` and `orchestrate` defaults. Before
the first CLI dispatch read `${CLAUDE_PLUGIN_ROOT}/skills/orchestrate/SKILL.md`,
`${CLAUDE_PLUGIN_ROOT}/skills/orchestrate/references/monitoring.md`, and
`${CLAUDE_PLUGIN_ROOT}/docs/orchestration-contract.md`. Include applicable repository rules in
the brief. Codex loads `AGENTS.md` but does not load `CLAUDE.md`.

Run records live outside every repository, at `$HOME/.claude/codex-runs/<repo-name>/<run-id>/`,
in upstream's layout (`journal.jsonl`, `<agent>/execution-NN/{prompt.md,events.jsonl,handoff.md}`).
This replaces upstream's `<repo>/.codex-orchestrator/runs/` for three reasons: a repository's
hooks may forbid writes in its main checkout (the work monorepo's do), worktree cleanup would delete
records kept inside a worktree, and they stay out of the worker's own working tree. Skip
upstream's `info/exclude` step, which only exists to hide the in-repo directory; still record the
repository baseline in `run_started` as upstream describes.

## What stays with the coordinator

Do it in Claude directly when any of these hold:
- It is a small fix with a known exact edit, affecting a few files and roughly under 50 lines,
  and the user did not hand it to Codex by name.
- It still needs investigation, live-system debugging, or a design decision.
- It needs cloud access, credentials, deploys, or production data. Codex has network access for
  builds and package downloads, but secrets and anything that changes live systems stay with
  Claude.
- It is a one-line follow-up fix after review.

Say in one line which way each piece went and why.

## Who owns what

Claude: understanding the feature actually requested, inspecting the code, resolving product and
architecture decisions, writing acceptance criteria and boundaries, dispatching, reviewing the real
diff, and accepting or rejecting. Codex: implementing the assigned behavior inside those
boundaries, running the named checks, and reporting evidence and blockers accurately. Codex never
widens product scope, introduces architecture, or decides unrelated improvements belong in the task.

## Defaults that narrow upstream

- Split a big job into independent pieces yourself and run them together. There is no fixed cap on
  concurrent Codex jobs (the user's choice, 2026-10-06, replacing the 2026-10-03 cap of 4): run as
  many as there are genuinely independent pieces. See "Running several jobs at once" below.
- No `planning` or `planning_review` agents.
- After acceptance, independently review the final diff before integrating it, as in Accept.
  Use a fresh Codex reviewer by default, moving on as above when it is out of usage.
- For each piece: one implementation execution, then Claude's verification. At most one targeted correction, by
  resuming the same session. If it still fails, stop and bring the unresolved issue back for a fresh
  decision. Never loop.
- Skip `config init` and `.codex-orchestrator/config.ini`. Pass worker settings explicitly.
- No `report.md` unless asked. Close a run with `local/codex-journal close`, which validates and
  appends `run_closed`.

## CLI worker settings

Set `EFFORT` and `EFFORT_REASON` for each execution, including corrections and reviews.
Use the chosen effort in both the command and the journal. Record the reason and actual tier.
For simple, well-specified, low-risk work, set `EFFORT=medium`. Check support once per
selected effort per session. Add `-c 'service_tier="fast"'` only while Fast mode is on.

```bash
EFFORT=high
EFFORT_REASON="Default for work spanning multiple components"
codex debug models | jq -e --arg effort "$EFFORT" '.models[] | select(.slug=="gpt-6.3-astra") | .supported_reasoning_levels[].effort | select(.==$effort)'
```

## Before dispatch

1. Establish the repository root from the checkout (`pwd`, `git rev-parse --show-toplevel`).
2. Create a worktree for the worker with the repository's own mechanism when it has one, otherwise
   `git worktree add`. Never let a worker write in the user's main checkout.
3. Create the run under `$HOME/.claude/codex-runs/` with the journal helper; it captures the
   repository baseline and Codex version. Record the task and repeat `--file` and `--acceptance`
   for each allowed path and criterion. Only one writer may journal a run directory at a time;
   each record atomically replaces the journal while preserving all existing bytes:

   ```bash
   JOURNAL="${CLAUDE_PLUGIN_ROOT}/local/codex-journal"
   "$JOURNAL" start --run-dir "$RUN_DIR" --run-id "$RUN_ID" --repo "$REPO" --goal "<run goal>"
   "$JOURNAL" task --run-dir "$RUN_DIR" --id task-01 --status active --goal "<task goal>" \
     --acceptance "<criterion>" --file "<allowed path>"
   ```
4. Take the scope baseline after the worktree is ready and before launch, and record it as
   `baseline_tree` in the `execution` entry:

   ```bash
   BASE_TREE="$("${CLAUDE_PLUGIN_ROOT}/local/codex-scope" snapshot "$WORKTREE")"
   ```

5. Write `prompt.md` from [assignment.md](assignment.md), the worker brief `opus-delegate` uses
   too. Every launch attempt gets a new `execution-NN` directory: the runner creates
   `events.jsonl` exclusively and refuses one that exists (`could not create events file …
   File exists`), so a relaunch after a failed start is the next number, never a reuse. Before
   launch, append the execution (the helper captures worktree HEAD and branch). Change
   `--service-tier default` to `--service-tier fast` only in Fast mode.

   ```bash
   "$JOURNAL" execution --run-dir "$RUN_DIR" --agent codex-impl-01 --execution execution-01 \
     --task task-01 --role implementation --model gpt-6.3-astra --effort "$EFFORT" --service-tier default \
     --effort-reason "$EFFORT_REASON" --worktree "$WORKTREE" --baseline-tree "$BASE_TREE" \
     --prompt "$EXECUTION_DIR/prompt.md" --events "$EXECUTION_DIR/events.jsonl" \
     --handoff "$EXECUTION_DIR/handoff.md"
   ```

## Dispatch

Launch under upstream's Background Launch Invariant: the Bash tool with `run_in_background: true`
and `description` set to the agent name. `gtimeout --foreground` sends SIGTERM to the runner only;
the runner then stops Codex's process group itself. Pick a finite limit for the task; 45m is the
default.

```bash
RUN_DIR="$HOME/.claude/codex-runs/<repo-name>/<run-id>"
EXECUTION_DIR="$RUN_DIR/codex-impl-01/execution-01"
gtimeout --foreground --signal=TERM --kill-after=60s 45m \
  env CODEX_ORCHESTRATOR_DELEGATED=1 python3 "${CLAUDE_PLUGIN_ROOT}/scripts/codex_orch_tools.py" run \
    --label codex-impl-01 --repo "$REPO" --role implementation \
    --events "$EXECUTION_DIR/events.jsonl" --prompt "$EXECUTION_DIR/prompt.md" \
  -- codex exec --json --output-last-message "$EXECUTION_DIR/handoff.md" \
     -m gpt-6.3-astra -c "model_reasoning_effort=\"$EFFORT\"" -c agents.max_threads=1 \
     -s danger-full-access -c approval_policy=never \
     -C "$WORKTREE" -
```

`CODEX_ORCHESTRATOR_DELEGATED=1` activates the machine-managed guard for this job. Before they run, it refuses git
commands that push the default branch or rewrite history (a push naming `main` or `master`,
`--all` or `--mirror`; merge, rebase, cherry-pick, revert, am),
`just pr`/`just ship`, GitHub PR, release, and API writes, and deploy and cluster-write commands.
Reads such as `gh pr view`, `git stash push`, and `rg` searches stay allowed. The guard is trusted
through `/etc/codex/requirements.toml`; managed-only policy skips repository, user, session, and
plugin hooks. The owner's ordinary sessions leave the environment gate unset.

After each execution, append its result. The helper reads `session_id` from the recorded events
path's `thread.started` event and carries forward the task and handoff paths. Repeat
`--changed-file` and `--caveat` as needed. The status vocabulary is fixed: an execution result is
`complete`, `blocked`, or `failed`, a task also takes `pending` and `active`, and validation rejects
anything else (`accepted`, `needs_correction`). Your verdict on the work goes in `verify` records
and `close --judgment`, never in a status:

```bash
"$JOURNAL" result --run-dir "$RUN_DIR" --agent codex-impl-01 --execution execution-01 \
  --status complete --summary "<observed outcome>" --changed-file "<path>"
```

## Running several jobs at once

Use parallel workers only when a large job splits into independent pieces.

1. **Split.** Break the job into pieces that touch disjoint files and do not need each other's
   results. A piece that needs another piece's code waits until that piece is accepted. Size each
   piece to fit the worker's context, including the instructions and verification output.
2. **Scale.** Follow the repository's concurrency limits. Run heavy work through
   `membrake exec` as required by the shared instructions. Parallel Rust pieces
   need separate cargo target dirs, which some repositories' worktree recipes create per worktree.
   Without separate dirs they queue on cargo's build lock.
3. **Isolate.** Give each piece its own worktree from the repository's mechanism, its own agent name
   in the same run (`codex-impl-01`, `codex-impl-02`, …), its own task and `files`, its own scope
   baseline, and its own background task. The one-correction limit applies per piece.
4. **Announce.** Before launching, tell the user in one line per piece what it does, which files it
   owns, and the effort chosen with its reason.
5. **Collect.** Verify each piece as it finishes, exactly as in Accept; a blocked piece does not stop
   the others. Integrate each accepted piece through the repository's workflow as its own slice.
   When pieces must ship together, combine them in one worktree after review. Rerun the checks and
   the independent review on the final combined diff before integration. Record it as a `verify`
   entry.

## Observe, resume, cancel

- Progress: the background task in `/tasks`, and upstream's `state` command. Use `monitor --log
  "$EXECUTION_DIR/events.jsonl"`; its `--repo --run-id` form looks inside the repository. Keep raw
  `events.jsonl` out of context unless diagnosing a specific failure.
- Close: `"$JOURNAL" close --run-dir "$RUN_DIR" --judgment passed --summary "<acceptance summary>"`.
  Use `blocked` when unresolved; repeat `--risk` and `--follow-up` for remaining items. It appends
  terminal updates for open tasks (`complete` for passed, `blocked` for blocked), preserves existing
  terminal states, validates, appends `run_closed` with that output, and validates again. A validation
  failure is reported and earlier records are never rewritten. `run_closed` requires `judgment`
  (`passed` or `blocked`) and `validation`, the pre-close validation output; `close` writes both.
  Every record's fields are in `${CLAUDE_PLUGIN_ROOT}/docs/orchestration-contract.md`.
- Correction: the one allowed correction resumes the same session as the next `execution-NN` under
  the same agent, with its own `prompt.md`, `execution` entry, and scope baseline. Apply the current
  CLI settings, including `-c 'service_tier="fast"'` only in Fast mode. Never use `--last`.
  `codex exec resume` rejects `-s` and `-C` (`error:
  unexpected argument '-s' found`), and upstream's resume example in `monitoring.md` does not carry
  the guard, so use this one: the sandbox goes in as `-c`, and `env -C` makes the worktree its
  working directory, and `SESSION_ID` comes from the previous execution's `thread.started` event.
  Verified on codex-cli 0.160.1 (2026-10-09): the resumed turn's rollout
  recorded the worktree as `cwd` and `danger-full-access` as its sandbox.

  ```bash
  SESSION_ID="$(jq -r 'select(.type=="thread.started").thread_id' "$RUN_DIR/codex-impl-01/execution-01/events.jsonl")"
  EXECUTION_DIR="$RUN_DIR/codex-impl-01/execution-02"
  gtimeout --foreground --signal=TERM --kill-after=60s 45m \
    env -C "$WORKTREE" CODEX_ORCHESTRATOR_DELEGATED=1 python3 "${CLAUDE_PLUGIN_ROOT}/scripts/codex_orch_tools.py" run \
      --label codex-impl-01 --repo "$REPO" --role implementation \
      --events "$EXECUTION_DIR/events.jsonl" --prompt "$EXECUTION_DIR/prompt.md" \
    -- codex exec resume --json --output-last-message "$EXECUTION_DIR/handoff.md" \
       -m gpt-6.3-astra -c "model_reasoning_effort=\"$EFFORT\"" -c agents.max_threads=1 \
       -c 'sandbox_mode="danger-full-access"' -c approval_policy=never \
       "$SESSION_ID" -
  ```
- Cancel: stop the background task. The runner exits 143 after stopping Codex. A timeout exits 124.
- Commands Codex started can outlive a timeout. Follow the global process rules. For jobs
  that require cleanup use `membrake exec --reap` at launch. Never search for processes to signal.

- After a cancel, timeout, or failure, keep the worktree exactly as it is. Do not reset, discard,
  or accept. Run the scope check, use `"$JOURNAL" result` with `--status blocked` or `failed` and what
  exists, and report the state.

## Accept

1. Read the handoff as claims, not evidence.
2. Compare changed paths with the assignment. Exit 1 lists out-of-scope paths; account for every
   one before going further:

   ```bash
   "${CLAUDE_PLUGIN_ROOT}/local/codex-scope" check "$WORKTREE" "$BASE_TREE" -- <allowed pathspecs>
   ```

3. Confirm the work is on GitHub and its history is plain: the handoff's branch is not the default
   branch, `git -C "$WORKTREE" ls-remote origin refs/heads/<branch>` prints
   `git -C "$WORKTREE" rev-parse HEAD`, and `git -C "$WORKTREE" reflog` holds no `merge`, `rebase`,
   `cherry-pick` or `reset` entry since the recorded `head`.
4. Read the actual diff. Evaluate every acceptance criterion by observation, and run the
   verification commands yourself. Record each with the helper (`--result` is `passed`, `failed`,
   `inconclusive`, or `skipped`; repeat optional `--evidence` for files):

   ```bash
   "$JOURNAL" verify --run-dir "$RUN_DIR" --id check-01 --task task-01 \
     --criterion "<criterion>" --method command --check "<exact command>" \
     --result passed --observation "<what you observed>"
   ```
5. Get a fresh independent review. Give the reviewer the original requirement, worktree's absolute
   path and actual final diff, including new untracked files. Omit the implementation handoff and
   your conclusions. For the default Codex review, use the dispatch above in the reviewed worktree
   with a new `codex-review-NN` agent and session, `--role review` in the journal and runner,
   and `-s read-only` in place of `-s danger-full-access`. Set `EFFORT=high` and
   `EFFORT_REASON="Independent review"` even after a medium implementation. Keep the current
   Fast setting. Never resume an implementation or previous review session for this gate.

   Record each applicable review as a `verify` entry using the helper above. Resolve material
   findings and repeat the review after any correction, fix after review, or combination of
   parallel pieces. Integrate only once the review covers the final diff.
6. Mark the task complete with `"$JOURNAL" task --run-dir "$RUN_DIR" --id task-01 --status complete`
   and integrate through the repository's own workflow. The worker commits its work
   on a named branch and pushes it, and the handoff names that branch and its head. The worker never
   pushes the default branch, opens or merges a pull request, or ships.

## What actually constrains the worker

- Implementation runs without a sandbox. The user chose `danger-full-access` on 2026-10-03, matching their everyday Codex
  config. `workspace-write` blocked Rust: crate downloads need the network, and cargo writes to the
  shared cargo home outside the worktree. Codex can therefore write anywhere the user can and use
  the network. `approval_policy=never` means it is never stopped to ask. `agents.max_threads=1` caps
  sub-agents at one concurrent child; Codex 0.159.2 offers no setting verified to remove them.
- Enforced by the machine-managed Codex PreToolUse guard (activated by
  `CODEX_ORCHESTRATOR_DELEGATED=1`): pushes to the default branch, history-rewriting git commands, ship, GitHub PR, release, and API writes, deploy, and
  cluster-write commands are rejected before they run. It reads each tool's real subcommand, so it
  catches them behind `git -C`/`-c`, `bash -c '...'`, `env`, `$(...)`, redirections, and full
  paths, while reads such as `gh pr view` or `git stash push` run. It stops ordinary mistakes, not
  a determined bypass: a Python one-liner or a script that runs them internally gets through. A
  command typed into an already-open interactive shell may not pass through the hook at all; that
  is a hypothesis, untested. A `codex-guard-canary` command is always refused, which proves the
  hook is loaded.
- The launcher's `gtimeout` limit covers Codex itself. See the timeout rule above.
- Detected after the run: `codex-scope` (content changes outside scope, including commits, untracked,
  staged, and unstaged), an unpushed branch or rewritten history, and Claude's diff review.
- Prompt instructions only: everything under RULES, including no sub-agents.
- Not covered: anything outside the worktree (other repositories, the main checkout, home
  directory files, network actions other than the blocked commands), ignored files, and temp
  dirs. `codex-scope` sees only the worktree, so the RULES against those are prompt
  instructions, not enforcement.
