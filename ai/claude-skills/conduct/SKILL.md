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

Workers, effort, Fast and reviewers follow global Roles and binding rules;
invoking this skill selects nothing different. Route each piece through the
`pstack` skill first: it names the playbook, and its Precedence section says
which playbook steps never apply here.

## How T3 Code runs the team

- `delegate_task` starts a child thread on any provider and model. Use
  `mode: "async"` (the default) and `isolation: "worktree"` for anything that
  edits files, so each child has its own checkout. Keep the task ID for
  `task_cancel` if needed.
- Completion: a child's result reaches this thread through T3's native
  delivery; follow the returned `next` and do not poll. The `pstack` skill's
  Waiting section covers launched threads' best-effort `notifyOnCompletion`
  and the one bounded fallback an armed goal needs.
- Call `orchestrator_capabilities` before the first dispatch in the thread.
  If the requested provider, model or settings are unavailable, report the
  failure and stop that piece. Never substitute another worker, except one:
  when Codex is out of usage, hand the same brief to Opus (`opus-delegate`)
  at once, for workers and reviews. Never stop or wait for the reset.
- When the owner names Neon, follow `neon-delegate`: its briefs carry extra
  rules, because Neon has none of the hooks that stop Claude and Codex
  committing, running heavy commands outside membrake, or calling `op`. When
  the owner names Claude or Opus, follow `opus-delegate`.
- `schedule_task` for recurring work, only when the owner asks for it.
- Send messages only to children this thread started. Never `t3_thread_send`,
  interrupt or steer any other thread: the owner forbids anything that nudges
  other sessions.

## Brief every child completely

A child sees nothing of this thread. Write each brief from the shared
assignment template (`assignment.md` beside `codex-delegate`,
`opus-delegate` and `neon-delegate`), with its PLAYBOOK section filled from
the route. Two children never own the same file. If they must, the second
waits for the first to merge.

## Check, then merge

- Read each child's report as claims. Inspect the actual diff in its
  worktree and run the acceptance checks yourself.
- Before merging or reporting completion, independently review the final diff.
  Start a fresh `delegate_task` with `role: "review"`, Codex GPT-6.3 Astra
  `high` unless the owner names another reviewer (Opus when Codex is out of
  usage), and a read-only brief.
  Give it the final diff including untracked files, the original requirement
  and the worktree's absolute path. A new worktree omits uncommitted edits.
  Repeat the review after a correction, a fix after review, or a combination
  of pieces.
- Commit through the repository's signed path, push, open the PR, and watch
  its checks until green. Nothing reaches `main` without a PR, and nothing
  merges that the caller asked you to hold.
- Give the same implementation worker at most one targeted correction.
  Report an unresolved failure. A Codex usage limit moves the piece to Opus
  at once; otherwise never change providers or models on failure, or relaunch
  a task because it is slow.

## Stop only for

Spending money, deleting data, production migrations, secrets, or a decision
that changes the goal. Everything else is yours to decide; say what you chose.

## Report

When the task is done: what merged (PR links), what each model did, what was
verified and how, and what is still open.
