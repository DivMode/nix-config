---
name: conduct
description: Lead a task from a T3 Code Claude thread. Follow global T3 role defaults, verify the results and obtain a fresh independent review.
argument-hint: "<the task or backlog to lead>"
disable-model-invocation: true
---

# Conduct

The task: `$ARGUMENTS`

You lead this task in T3 Code. Plan, split, delegate and verify. Keep informational
questions read-only. Write code yourself only when a piece is too small to hand off.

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
  Set the role explicitly and use the targets in global rule 1. Report a
  denial and stop that piece, as for unavailable settings, usage limits or a
  model mismatch. Never bypass controls, lower the effort or switch workers.
- Include the extra safeguards from `neon-delegate` in every Neon brief, including
  reviews. Neon lacks the commit, heavy-command and `op` hooks. Follow
  `opus-delegate` for named Claude work. Global T3 rules govern both skills.
- `schedule_task` for recurring work, only when the owner asks for it.
- Send messages only to children this thread started. Never `t3_thread_send`,
  interrupt or steer any other thread: the owner forbids anything that nudges
  other sessions.

## Brief every child completely

A child sees nothing of this thread. For non-review work use the shared
assignment template (`assignment.md` beside `codex-delegate`,
`opus-delegate` and `neon-delegate`), with its PLAYBOOK section filled from
the route. Serialize work on the same file.

## Verify and review

- Read each child's report as claims. Inspect the actual diff in its
  worktree and run the acceptance checks yourself.
- Before merging or reporting completion, independently review the final diff.
  Follow the coordinator checks in `~/.config/nix-config/ai/t3-references/review.md`.
  Leave review pending unless you can verify enforced read-only access.
  Start a fresh `delegate_task` with `role: "review"` and that template.
  Use the global Gemini 4 Neon review target unless the owner overrides that role.
  Give it the original requirement, exact revision and complete sanitized diff
  including intended untracked files. Never share the writer's checkout.
  Repeat the review after a correction, a fix after review, or a combination
  of pieces.
- For authorized changes, commit through the repository's signed path, push,
  open the PR and watch its checks until green. Stop at a ready PR unless
  the owner explicitly authorizes merging. Nothing reaches `main` without a PR.
  Apply every repository protection.
- Give the same implementation worker at most one targeted correction.
  Report an unresolved failure. Never relaunch a task because it is slow.

## Other limits

Stop for spending money, deleting data, production migrations, secrets, or a
decision that changes the goal. Make routine decisions and say what you chose.

## Report

Report PR links and status, what each model did, what was verified and how,
and what is still open.
