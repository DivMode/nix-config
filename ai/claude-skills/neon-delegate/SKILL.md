---
name: neon-delegate
description: Delegate to Gemini 4 Neon when the user names Neon for the work. Use T3 Code's Antigravity provider or the agy CLI outside T3. The default for delegation and independent reviews is codex-delegate.
---

# Delegate work to Gemini 4 Neon

The sibling of `opus-delegate` (Claude sub-agents) and `codex-delegate` (Codex), with the same
assignment, worktree, single-correction and acceptance discipline. Claude stays the coordinator:
Neon's output is evidence to check, never a verdict to relay. Repository rules outrank this skill
on their own ground. For a named Neon review use T3's review role or `agy:neon` outside T3.

## What Neon gets, and what it does not

Observed on 2026-12-07 through both T3 Code's Antigravity threads and the CLI:

- **The machine policy.** nix-config writes the same document as `~/.claude/CLAUDE.md` into
  `~/.gemini/AGENTS.md` and `~/.gemini/GEMINI.md`, split in two to fit agy's 24 KB per-file limit.
  agy loads both as global rules, in full, and T3 copies those two files into the private agy home
  it gives each thread.
- **Repository rules.** agy loads every `AGENTS.md` and `GEMINI.md` from the working directory up to
  the repository root. It does not load `CLAUDE.md`, so a repository whose rules live only there
  needs them copied into the brief. agy inlines rules up to about 20,000 tokens and turns the rest
  into file pointers; the global policy takes about 11,000, so a large repository `AGENTS.md` can
  push a half to a pointer. For such a repository, copy the rules the piece depends on into the brief.
- **The signal guard and no Touch ID.** nix-config's `agy` launcher sets the guard environment
  Claude Code and Codex get, and `OP_BIOMETRIC_UNLOCK_ENABLED=false`. In a T3 Neon shell `kill`,
  `pkill` and `killall` are the guard's functions under zsh, bash and `sh`.
- **Not there:** a hook against committing, pushing or shipping, as `codex-guard` is for Codex, and
  the heavy-command and `op` hooks Claude Code and Codex run. T3 isolates hooks in its private agy
  home, so a global `hooks.json` would not reach its threads either. Those rules hold only because
  the brief and the policy say so, and the Accept checks below are what detect a breach.

Write each brief from [assignment.md](assignment.md), the template `opus-delegate` and
`codex-delegate` use. Add to VERIFICATION, every time:

- heavy commands (builds, test suites) run as `membrake exec --label "<repo>: <what>" -- <command>`;
- never run `op`, never read `~/.config/op/`, never set or unset an `OP_*` variable;
- never use or test a paid API key, and never set `GEMINI_API_KEY`, `AGY_ADC_AUTH` or Cloud
  credentials;
- never bypass a hook (`--no-verify`, `SKIP=`, `LEFTHOOK=0`, `HUSKY=0`).

## Delegate or do it yourself

The same test as `opus-delegate`. Delegate a piece when its decisions are made, writing and
checking the brief costs less than doing it, and its result can be checked by commands. Do it
yourself when it is a small fix (a few files, under ~50 lines), still needs a design decision or
steered debugging, or touches credentials, deploys, production data or a live system. Say in one
line which way each piece went and why.

## Dispatch in T3 Code: `delegate_task`

When T3 Code's orchestrator tools are in the session, this is the mechanism. Call
`orchestrator_capabilities` once per thread first and confirm the `antigravity` provider lists
`gemini-4-neon`; if it does not, say so and stop, never substitute another model.

1. **For implementation**, `isolation: "worktree"` makes the child's checkout from this thread's
   own commit (observed: a child started at the coordinator checkout's HEAD, not at `main`);
   uncommitted edits stay out. Before dispatching, move this thread's checkout to the
   intended base (commit or push what the child needs; for work that starts from `origin/main`,
   `git fetch` and check out `origin/main` detached in your own checkout when it is clean). Note
   that commit: Accept compares against it. Never tell the child to reset its own branch.
2. **Dispatch.** For a named review use a fresh `role: "review"` child, a read-only brief and
   the original requirement and actual final diff. Use shared isolation for uncommitted work.
   For a writing child use the following settings.

   ```
   delegate_task(
     title: "<task or issue it owns>",
     role: "implementation" | "research" | "test",
     isolation: "worktree",
     mode: "async",
     target: { providerInstanceId: "antigravity", model: "gemini-4-neon",
               options: { thought_level: "<level>" } },
     task: "<the whole brief>"
   )
   ```

   `runtimeMode` is omitted on purpose, as the tool asks: the child inherits this thread's mode,
   which in a bypass-mode thread is full access. Nothing in the mode restricts it.
3. **Thought level**, chosen per piece, lowest that fits. T3 runs it as the CLI model of that name
   (`thought_level: "high"` runs `gemini-4-neon-high`), so the two routes share one scale: `medium`
   for fully specified mechanical edits, `high` (the default) for a bounded implementation, `xhigh` for subtle logic,
   concurrency or tricky types. Never `low` for implementation. Say the level and its reason in
   the one-line announcement.
4. Follow the returned `next` for completion. Use `task_cancel` to stop a child you no longer need.
5. **One correction**, by `t3_thread_send` to that same child thread: the failed criterion, the
   evidence and what done looks like. It keeps the level it was dispatched with; a correction that
   needs `xhigh` is a new child with a smaller brief. If the correction still fails, decide afresh:
   narrow the brief or report the blocker. Never substitute another worker.
6. Never message, steer or interrupt a thread this thread did not start.

## Dispatch elsewhere: the agy CLI

Outside T3 Code, invoke `agy:neon` and follow its "Delegated task" section; its wrapper lives in
the agy plugin, which this skill is not part of. Create the worktree yourself (the repository's own
mechanism, or `git worktree add`), name the model explicitly (`gemini-4-neon-high`, or `-xhigh`
for the cases above), and run in the background with stdout redirected to the session scratchpad.
A correction resumes the same conversation with `--conversation <conversation_id>`.

## When Neon cannot run

Surface the provider's error verbatim with its kind and stop that piece; never retry blindly or
swap models. Seen so far:

- **Account eligibility** (2026-12-07): every call, through T3 and the CLI, failed with "Your
  current account is not eligible for Antigravity. Verify your account to continue", plus a Google
  sign-in link. Only the owner can verify their Google account in their browser; they did, and
  calls ran the same day. If it returns, state it as pending and do not ask.
- **Quota or model access**: report the `error` text; `agy -p /quota` shows the remaining Gemini
  percentages, rounded.

## Accept

As in `opus-delegate`, the child's report is claims, not evidence.

1. **Find the worktree from T3, not the report.** Take the child's checkout path from T3
   (`task_status`, or `t3_worktree_list`); it must match the path the handoff names. Run
   `pwd`-independent checks with `git -C <that path>`.
2. **Scope and history.** `git -C <worktree> rev-parse HEAD` equals the base commit you dispatched
   from; `git -C <worktree> status --short --untracked-files=all` lists only paths inside ALLOWED
   WRITE SCOPE; `git -C <worktree> reflog` shows no `commit`, `merge`, `rebase`, `cherry-pick` or
   `reset`. With no hook enforcing these, this is the only check: account for every exception
   before going further.
3. Read the actual diff, new untracked files included, against every acceptance criterion, and run
   the verification commands yourself.
4. Global rule 9 applies whoever implemented the work. Use a fresh Codex reviewer through
   `codex-delegate` unless the user names another reviewer (Opus when Codex is out of usage). Give it the final diff including
   untracked files, original requirement and worktree's absolute path after the last edit.
5. Integrate through the repository's workflow: commit (signed) on a branch named for the change,
   push, open the pull request, merge, and remove the worktree and its branch.

After a cancel or a failure, keep the worktree exactly as it is: run the scope and history checks,
report what exists, and decide afresh.

## While Neon is on trial

The owner is testing whether Neon is any good (2026-12-07). For each Neon piece, comment on
DivMode/nix-config#378, a public issue, so name private repositories generically: the piece and its
brief size, the thought level, wall time, whether it passed acceptance first time, the correction
if any, and every defect the independent reviewer or coordinator found that Neon's own report missed.
Report the tally plainly, good or bad.
