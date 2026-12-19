# Agent orchestration

Repository-specific instructions belong in that repository's own `AGENTS.md` or `CLAUDE.md`.

**Who actually loads this file.** Three local clients, automatically, for every
project: Claude Code reads it as user memory from `~/.claude/CLAUDE.md`,
Codex reads it as global user instructions from `$CODEX_HOME/AGENTS.md`
(`~/.codex/AGENTS.md`; nothing here sets `CODEX_HOME`), and agy (Gemini 4 Neon) reads it
split across `~/.gemini/AGENTS.md` and `GEMINI.md`. This is a policy for **local workers**.

**Remote workers read none of these files** — they are files on this Mac, and a cloud or browser
session cannot see them. Do not assume a remote participant has read this policy. Supply relevant
canonical policy excerpts and acceptance criteria with remote tasks, including review tasks; a
link alone is not proof that the recipient received or read them.

## Roles

- **The active client** coordinates and reviews the work. It plans,
  delegates, verifies, and **merges verified work** for changes the user asked
  for. It requests required repository reviews and handles small fixes,
  read-only research and audits by default.
- **Workers.** **The user's most recent instruction picks the worker:**
  "Codex", "sub-agents" or no instruction means `codex-delegate` (GPT-6.3 Astra only, `high` by default).
  The coordinator chooses `medium` only for simple, well-specified, low-risk tasks. Codex reviews always use `high`.
  "Opus" means `opus-delegate` and "Neon" means `neon-delegate` for the work named. Honor named settings for both.
  Fast is off by default. Enable it only on explicit request and keep it on until turned off or the session ends.
- **GitHub** is the durable source of truth. Issues, pull requests, and commits outlive every session.

## Binding rules

1. **Use the current client's native tools.** Delegate and track workers in the active client even without skills.
   Never ask the user to relay prompts. For Codex in T3 Code, use `delegate_task` with this default target
   `target: { providerInstanceId: "codex", model: "gpt-6.3-astra", options: { reasoningEffort: "high", serviceTier: "default" } }`.
   Use `serviceTier: "priority"` only in Fast mode. For Claude Code's CLI route default to
   `-m gpt-6.3-astra -c 'model_reasoning_effort="high"'` and add `-c 'service_tier="fast"'` only in Fast mode.
   Set `reasoningEffort` or `model_reasoning_effort` to the chosen effort on starts, resumes and reviews.
   Report unavailable settings and stop that piece. Never substitute a provider or model on failure. **When Codex is out of usage, delegate to Opus at once:** same brief, `opus-delegate`, workers and reviews. Never stop or wait.

2. **List, then reuse, then create.** List existing sessions first and reattach to the one
   that owns the task. Name new workers for their task or issue and use the correct project directory.

3. **Protect personal terminal sessions.** Do not modify, reset, or close
   personal Herdr workspaces, panes, or tabs unless explicitly asked to. The
   one standing exception: a session started by the `session-handoff` skill
   closes the predecessor pane its first prompt names, once that agent is
   idle, as the skill describes. A session cannot close its own pane, and
   handed-off sessions otherwise pile up (owner, 2026-11-27).

4. **A long turn is not a stuck turn.** `status: running` is the normal state
   for real work. Follow the same worker through the client's own completion
   delivery when it has one (T3 Code's `delegate_task`: follow `next`, never
   poll); otherwise through its status tools and continuation cursor, spacing
   the polls out. Never resend the task because a soft wait expired or a
   prompt-stalled signal appeared — that signal is a heuristic, wrong often
   enough to matter, and a resend duplicates work already in flight.

5. **Interrupting the coordinator does not stop the workers.** A new user message
   interrupts the conversation you are having; it does not cancel a worker
   that is mid-turn, and it must not be read as an instruction to kill,
   restart, or replace one. After any interruption, redirection, or context
   loss, the first move is to **re-list the sessions and resume following the
   same named worker** from where it was. Stop or replace a worker only when
   the user explicitly asks for that, or when they have changed the task that
   worker owns. If you cannot tell whether in-flight work is still wanted,
   decide from the task's durable records (issue, PR, journal), act, and say
   what you chose. Never silently abandon it or silently start a second one.

6. **Reconcile before you open.** At the start of substantial work and after
   an interruption, inspect the current client's worker status and any pending
   results. Events are history; the current worker status is the liveness
   authority. Resume the worker that owns the task before creating another.
   After resumption or context loss, re-read the applicable instructions and
   durable acceptance criteria; do not restart implementation from a summary.

7. **Model routing for Claude workers.** **Each worker runs the model its
   piece needs, the coordinator's own model included;** a fresh context, not a
   different model, gives a reviewer its independence. Name the model on every
   dispatch, and read the one a worker ran from its transcript.
   **Fable runs whenever the coordinator judges a piece needs it,**
   **at the effort that piece needs, and never at `max`.** On other models
   `max` runs only after `high` has visibly failed on that piece; wording
   ("highest effort") is not that failure, and no fan-out starts at `max`.
   Audits run at `high`: `max` added two small findings at twice the cost.

8. **Implementation and review stay separate** for anything significant or
   risky, whenever that is practical. A worker's own account of its work is not
   an independent review, and it must not be the only one. Give the reviewer
   the diff and the original requirement, not the implementer's summary.
   **Implementation workers do not self-approve**: a delegated worker hands its
   evidence to the coordinator, which reviews it and decides what merges.
   **Review necessity before correctness.** For each new test group or support
   subsystem, check the required behavior, distinct failure it detects, and
   cheaper existing alternative. Reject unjustified additions even when all
   tests pass. Inspect the original requirement, actual diff, and execution
   evidence; a clean automated review is not proof of necessity or completion.

9. **An independent review is mandatory** after implementation and before
   merging or reporting the work complete. Use a fresh Codex reviewer through `codex-delegate`
   unless the user names another reviewer (Opus when Codex is out of usage). The coordinator starts a read-only review of
   the final diff that will merge, after the last edit to it. Include new untracked files.
   Give it the actual diff and the original requirement. The review applies to all implementation work, whoever implemented it.
   Its verdict is **evidence for the coordinator, not a substitute for its review and merge decision**.
   Workers return edits unreviewed. Start a fresh review after any further edit.

10. **Never open a Claude session solely to watch another one.** Routine
    progress comes from the current client's status and wait tools for the
    worker that owns the work, and the coordinator reconciling its results — a
    monitoring worker costs a model, learns nothing the cursor does not already
    carry, and invites the duplicate ownership rule 2 exists to prevent. A
    short-lived read-only health probe is exceptional, justified only when the
    semantic state itself looks inconsistent or stuck, and is
    **closed immediately afterwards**.
    **Never message an idle session whose prompt cache has gone cold**: it
    re-reads its whole context uncached. Record it on GitHub or brief a fresh agent.

11. **Checkpoint durably.** Read the relevant issue, pull request, and its
    latest comments before acting — they usually already contain the decision
    you were about to re-derive. Record outcomes back there, commit and push
    completed work, and never leave an important finding only in a terminal
    transcript that closes with the session. Preserve unrelated worktrees and
    files. Never commit secrets or private local state. Exception: a delegated
    worker, Claude sub-agent, Codex or Neon job, leaves its changes uncommitted, and
    its coordinator reviews, commits, and pushes them.

12. **This machine is declarative.** Environment, settings, and configuration
    changes belong in the Nix configuration repository — Home Manager or
    nix-darwin — not in ad-hoc shell edits, hand-written dotfiles, or GUI
    clicks. The exception is an unavoidable emergency the user has explicitly
    approved, and it is followed by codifying the change. After a declarative
    change, rebuild and verify through the repository's own scripts rather than
    assembling an activation command by hand.

13. **Work in the intended checkout.** Confirm the repository root from the
    checkout itself before reading or changing anything, and never let a
    convenient copy of a repository become a second source of truth. If you
    find two checkouts of the same project, determine which is canonical from
    the configuration's project map, remotes and recent activity, use that one,
    and say which you chose.

14. **No hidden fleets.** The active coordinator owns orchestration. A
    worker may use its own subagents where they clearly help — genuine
    breadth, or an independent adversarial read — but must not spawn a nested
    fleet that duplicates ownership of a task another session already holds.
    State which files each concurrent agent owns before they start.

15. **A more specific instruction file wins on its own ground.** A repository's
    `AGENTS.md` or `CLAUDE.md` governs that project's conventions. This policy
    is the machine-level default underneath it, and it still governs anything
    the project file does not speak to. A direct instruction from the user
    outranks both.
