---
name: opus-delegate
description: Delegate implementation, debugging, review or research to Claude workers, by default for implementation in T3 Code and elsewhere when the user names Opus or Claude for that work.
---

# Delegate work from the Opus coordinator to Claude sub-agents

Use the active client's native tools. In T3 Code use `delegate_task` with the worker target in the
global instructions (Claude Opus 5.6 `xhigh`), not the routing table below, unless the owner names
another model. Outside T3, use the Agent tool and `SendMessage` as described below. A named model
takes precedence over the Claude routing table. When the selected provider is out of usage, or it,
its effort or tier is unavailable, the same brief goes at once to the next one (work: Opus, Astra
`xhigh`, Neon); outside T3 this skill takes every piece Astra would have taken when Codex is out of
usage.

## Delegate or do it yourself

Decide for each piece, even inside a job the user said to use sub-agents for.

Delegate a piece when all of these hold:
- Its decisions are made. What remains is execution, an investigation with a clear question, or an
  independent review.
- Writing and checking the assignment costs less than doing it: many files, one transformation
  repeated across a codebase, a long edit-test-fix loop, or one of several independent pieces that
  can run side by side.
- Its result can be checked by commands or observation.

Do it yourself when any of these hold:
- It is a small fix: a few files, roughly under 50 lines, or the exact edit is already known.
- It still needs a product, architecture, or design decision, or live debugging you are steering.
- It needs credentials, deploys, production data, or a change to a live system. Those stay with
  the coordinator.

An explicit request to delegate a specific change wins. Small follow-ups after review, such as a
one-line fix, are yours. Say in one line which way each piece went and why.

## Who owns what

You: the feature actually requested, inspecting the code, product and architecture decisions,
acceptance criteria and boundaries, dispatch, reviewing the real diff, running the checks,
opening the pull request, and merging. The worker: the assigned behavior inside those boundaries,
the named checks, an accurate report of evidence and blockers, and its work committed and pushed
to a named branch (no pull request, never the default branch).

## Choose the worker for each piece

**Each worker runs the model its piece needs, the coordinator's own model included** (owner,
2026-12-03, replacing the 2026-10-09 rule that a worker never runs the coordinator's model). A
worker starts with a fresh context, so sharing the coordinator's model costs it no independence.
A reviewer's independence comes from that fresh context and from being given the diff and the
requirement rather than your conclusions. The independent review before merging is a separate gate.
Choose each worker's model and effort for its piece; no model is off limits because the
coordinator runs it. Pass `subagent_type`, `model`, and `effort` on every dispatch.

Routing within an explicit Claude assignment outside T3:

| Piece | `subagent_type` | `model` | `effort` |
| --- | --- | --- | --- |
| Fully specified mechanical edit | `implementation` | `sonnet` | `medium` |
| Bounded implementation, debugging | `implementation` | `sonnet` | `high` |
| Subtle logic, security guards, concurrency, tricky types, or a correction | `implementation` | `sonnet` | `xhigh` |
| Independent review of a diff | `general-purpose` | `sonnet` | `xhigh` |
| Plan, or research against primary sources | `Plan` / `research` | `sonnet` | `high` |
| Code audit or dead-code sweep | `general-purpose` | `sonnet` | `high` |
| Narrow read-only search or inspection | `Explore` | `haiku` | `low` or `medium` |

Use `opus` or `fable` instead of `sonnet` in any row whose piece is hard enough to need it,
whatever model the coordinator runs.

- `model` is always explicit: omitted, it silently inherits the coordinator's model instead of
  the one chosen for the piece. `fable` whenever a piece needs it, never at `max`.
- Verify the routing after each first dispatch:
  `grep -o '"model":"[^"]*"' <the task's output file> | sort | uniq -c` prints the model the
  worker really ran. Say it in the dispatch report.
- `effort` is the lowest level the piece needs. `max` runs only after `high` on the same model has
  visibly failed on that piece, never with `fable`, and never for a whole fan-out.
- Tooling follows the type. A narrow read-only search goes to `Explore`, which has no edit tools and
  reads excerpts, so audits that must read whole files go to `general-purpose`; `Explore` still
  has Bash, so read-only remains an instruction for anything it runs.
- Start every worker fresh, with the assignment as its whole brief. A `fork` carries the entire
  conversation and always runs on the session's model, so never use one for delegated work.
- Workers run on this Mac. `isolation: "remote"` runs one in the cloud, where this machine's
  instructions and tools are absent; use it only when the user asks.

## One worktree per writing piece

Every piece that writes gets its own worktree, so the user's main checkout and parallel pieces never
share files. Read-only pieces need none.

- **The repository has a worktree mechanism** (a recipe or script its instructions name; some
  create per-worktree build directories): create the worktree with it, record its absolute path, and
  dispatch without `isolation`. The worker starts in your directory, not the worktree, so the
  assignment's root check and absolute paths are what keep it there.
- **It has none**: dispatch with `isolation: "worktree"`. The tool creates
  `<repo>/.claude/worktrees/agent-<id>` on branch `worktree-agent-<id>` and starts the worker there,
  with `pwd` and `git rev-parse --show-toplevel` both printing that path (observed 2026-10-09). An
  unchanged worktree is removed with its branch when the worker finishes; a changed one is kept.

## Assign

Write each brief from [assignment.md](assignment.md), the template `codex-delegate` uses
too. Its REPOSITORY AND WORKTREE section carries the root check every worker runs first.

## Dispatch

1. Look for a worker that already owns the piece and continue it with `SendMessage` rather than
   starting a second, unless it has sat idle long enough for its prompt cache to go cold: a message
   then re-reads its whole context at full price, so brief a fresh worker.
2. Announce one line per piece: what it does, the files it owns, and the model and effort with the
   reason.
3. One Agent call per piece, with `description` naming the piece. Independent pieces go in the same
   message so they run concurrently. Pieces own disjoint files; a piece that needs another's code
   waits until that piece is accepted. The number of workers comes from how the work splits, not a
   quota.
4. Workers run in the background and you are notified as each finishes. Until then you know nothing
   of its result: carry on with other work. A long run is not a stuck one, and a new message from
   the owner interrupts you, not your workers: list them and pick up where they are.
   `TaskStop` cancels a worker.

## Correct at most once

When a criterion fails, send one targeted correction to the same worker with `SendMessage`: the
failed criterion, the evidence, and what done looks like. Brief a fresh worker instead when the
first has sat idle long enough for its prompt cache to go cold, or when the correction needs a
different model or effort. Dispatch it without `isolation`, naming the existing
worktree's absolute path, so it continues there rather than in a new one. Either way it is the one
correction. If the
piece still fails, stop and bring the unresolved issue back for a fresh decision.

## Accept

1. Read the handoff as claims, not evidence.
2. Check scope and that the work is on GitHub. `git -C <worktree> diff --name-only <base>` and
   `git -C <worktree> status --short --untracked-files=all` list only paths inside ALLOWED WRITE
   SCOPE. The handoff's branch is not the default branch, and `git -C <worktree> ls-remote origin
   refs/heads/<branch>` prints the worktree's HEAD. `git -C <worktree> reflog` shows the worktree's
   creation and `commit` entries only, with no `merge`, `rebase`, `cherry-pick` or `reset`; the
   reflog records every HEAD move, including one made before the worker reported its HEAD.
   Account for every exception before going further.
3. Read the actual diff, new untracked files included. Evaluate every acceptance criterion by
   observation and run the verification commands yourself.
4. Get a fresh independent review before integrating or reporting completion (T3: Neon `high`, then
   Astra `high`, then Opus; elsewhere `codex-delegate`). Give the reviewer the actual final diff,
   new untracked files, original requirement and worktree's absolute path. Repeat after a correction,
   a fix after review or a combination of pieces.
5. Integrate only within the authorized scope, following the repository's signing and PR rules, and
   merge the reviewed head once its checks pass. Cleanup requires separate authority.

After a cancel or a failure, keep the worktree exactly as it is: run the scope check and report
what exists, for a fresh decision.

## What actually constrains a worker

- Enforced: the tool set of its `subagent_type` (edit tools present or absent; Bash can write
  either way), its `model`, and its `effort`.
- Location, not a boundary: the worktree is where the worker starts. It can still write elsewhere
  by absolute path.
- Prompt instructions only: everything under the assignment's RULES, including commits only on its own
  named branch, a push of that branch alone, and no pull request. The scope, push and reflog checks
  in Accept detect a breach afterwards.
- Not covered: files outside the worktree, ignored files, and temp directories. The status check
  sees only the worktree.
