---
name: conduct
description: Lead a task from a T3 Code Claude thread. Delegate to Codex GPT-6.3 Astra high by default, check the results, obtain an independent review and merge. Honor explicit worker choices.
argument-hint: "<the task or backlog to lead>"
disable-model-invocation: true
---

# Conduct

The task: `$ARGUMENTS`

You are the lead for this task, in a T3 Code thread. You plan, split, delegate,
check and merge. Write code yourself only when a piece is too small to hand off.
Follow global Roles for the work the owner names. Invoking this skill does
not select a different worker.

## How T3 Code runs the team

Use the active thread's orchestrator tools for delegated children.
When the owner names Neon for implementation, follow `neon-delegate`: its briefs carry
extra rules, because Neon has none of the hooks that stop Claude and Codex committing,
running heavy commands outside membrake, or calling `op`.

- `delegate_task` starts a child thread on any provider and model. Use
  `mode: "async"` (the default) and `isolation: "worktree"` for anything that
  edits files, so each child has its own checkout. Follow the returned `next`
  for completion. Keep the task ID for `task_cancel` if needed.
- Call `orchestrator_capabilities` before the first dispatch in the thread.
  If the requested provider, model or settings are unavailable, report the
  failure and stop that piece. Never substitute another worker.
- `schedule_task` for recurring work, only when the owner asks for it.
- Send messages only to children this thread started. Never `t3_thread_send`,
  interrupt or steer any other thread: the owner forbids anything that nudges
  other sessions.

## Choose the worker

Use `codex-delegate` for delegated work and mandatory independent reviews by
default. For Codex use only GPT-6.3 Astra. Choose `reasoningEffort` per task,
including corrections. Use `medium` only for simple, well-specified, low-risk
work and `high` otherwise. Always use `high` for reviews. Use Fast only on
explicit request, then keep it on until turned off or the session ends.

If the owner names Claude or Neon for a piece, follow `opus-delegate` or
`neon-delegate` for that piece using T3's provider tools. Choose the reviewer
separately under global rule 9.

## Brief every child completely

A child sees nothing of this thread. Each `delegate_task` brief states:

1. the goal and the acceptance criteria, as observable checks;
2. the absolute repository root, and that it must run `pwd` and
   `git rev-parse --show-toplevel` and confirm them before touching files;
3. the files it owns, and that it must not edit anything else;
4. the verification command, run through
   `membrake exec --label "<repo>: <what>" -- …` for anything heavy;
5. that it leaves its changes **uncommitted** and reports what it changed and
   the command output, pasted, not summarised;
6. that it never signals processes it did not start, never runs `op`, and
   never bypasses a hook or guard.

Two children never own the same file. If they must, the second waits for the
first to merge.

## Check, then merge

- Read each child's report as claims. Inspect the actual diff in its
  worktree and run the acceptance checks yourself.
- Before merging or reporting completion, independently review the final diff.
  Start a fresh `delegate_task` with `role: "review"` and a read-only brief.
  Give it the final diff including untracked files, the original requirement
  and the worktree's absolute path. A new worktree omits uncommitted edits.
  Repeat the review after a correction, a fix after review, or a combination
  of pieces.
- Commit through the repository's signed path, push, open the PR, and watch
  its checks until green. Nothing reaches `main` without a PR.
- Give the same implementation worker at most one targeted correction.
  Report an unresolved failure or usage limit. Never change providers or
  models on failure, or relaunch a task because it is slow.

## Stop only for

Spending money, deleting data, production migrations, secrets, or a decision
that changes the goal. Everything else is yours to decide; say what you chose.

## Report

When the task is done: what merged (PR links), what each model did, what was
verified and how, and what is still open.
