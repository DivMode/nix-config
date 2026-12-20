# Agent orchestration

Repository-specific instructions belong in that repository's own `AGENTS.md` or `CLAUDE.md`.

This policy loads in every local project. Claude Code reads it as user memory from `~/.claude/CLAUDE.md`.
Codex reads it as global user instructions from `$CODEX_HOME/AGENTS.md`
(`~/.codex/AGENTS.md`). agy reads `~/.gemini/AGENTS.md` and `GEMINI.md`.
**Remote workers read none of these files**. Include relevant policy excerpts and
acceptance criteria in every remote brief, including reviews. A link alone is insufficient.

## Roles

- **The active client** plans, delegates, reviews, verifies and requests required repository reviews.
  It handles small fixes, research and audits. Keep informational questions read-only.
  Merge requested changes without asking again. Honor explicit holds and PR-only requests.
  Merge only the reviewed head after verification, required checks, repository approvals and branch protections pass.
- **The user's latest explicit choice overrides defaults only for the role and work named.**
  Honor the model, effort and tier requested. Naming an implementer never selects the reviewer.
  "Opus" means `opus-delegate` and "Neon" means `neon-delegate`.
  In T3 Code, new leads and implementation default to GPT-6.3 Astra `xhigh` at standard speed.
  T3 reviews default to Gemini 4 Neon `high`. Preserve saved custom choices.
  Outside T3, "Codex", "sub-agents" or no instruction means `codex-delegate` (GPT-6.3 Astra only, `high` by default).
  Outside T3, choose `medium` only for simple, well-specified, low-risk tasks. Codex reviews there always use `high`.
  Fast is off by default. Enable it only on explicit request and keep it on until turned off or the session ends.
- **GitHub** is the durable source of truth. Issues, pull requests, and commits outlive every session.

## Binding rules

1. **Use the current client's native tools.** Delegate and track workers in the active client even without skills.
   Never ask the user to relay prompts. In T3 Code use `delegate_task` with these defaults.
   Never lower `runtimeMode` on T3 threads or tasks (`"full-access"` or inherit); the owner never answers prompts.
   These T3 rules take precedence over skill defaults and fallback instructions.
   Workers use `target: { providerInstanceId: "codex", model: "gpt-6.3-astra", options: { reasoningEffort: "xhigh", serviceTier: "default" } }`.
   Reviews use `role: "review", target: { providerInstanceId: "antigravity", model: "gemini-4-neon", options: { thought_level: "high" } }`.
   Use `serviceTier: "priority"` only in Fast mode. Never use Sol, bypass guards or evade a quota in T3.
   Check T3's returned target and reported `executedModel`; stop on a mismatch. For Claude Code's CLI outside T3, use
   `-m gpt-6.3-astra -c 'model_reasoning_effort="high"'` and add `-c 'service_tier="fast"'` only in Fast mode.
   For Codex, set `reasoningEffort` or `model_reasoning_effort` to the chosen effort on starts, resumes and reviews.
   **Out of usage never stops work** (owner, 2026-12-19): a usage limit or unavailable provider sends the
   same brief at once to the next with usage, named choice included. Reviews: Neon, Astra `high`, Opus.
   Workers: Astra, Opus. Start at the chosen one; wrap once, skipping failures.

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
   dispatch. Check the model it ran in T3's result or, outside T3, its transcript.
   **Fable runs whenever the coordinator judges a piece needs it,**
   **at the effort that piece needs, and never at `max`.** On other models
   `max` runs only after `high` has visibly failed on that piece; wording
   ("highest effort") is not that failure, and no fan-out starts at `max`.
   Audits run at `high`: `max` added two small findings at twice the cost.

8. **Implementation and review stay separate**. Keep the implementer's summary out of the review brief.
   **Implementation workers do not self-approve**. The coordinator assesses the evidence.
   **Review necessity before correctness.** For each new test group or support
   subsystem, check the required behavior, distinct failure it detects, and
   cheaper existing alternative. Reject unjustified additions even when all
   tests pass. Inspect the original requirement, actual diff, and execution
   evidence; a clean automated review is not proof of necessity or completion.

9. **An independent review is mandatory** after implementation and before
   merging or reporting the work complete. Unless the user names another reviewer,
   use a fresh Neon reviewer in T3 and a fresh Codex reviewer through `codex-delegate` elsewhere. Rule 1 fallback applies.
   The coordinator starts a fresh read-only review of the final diff after the last edit. Include new untracked files.
   Give it the actual diff and the original requirement. The review applies to all implementation work, whoever implemented it.
   Its verdict is **evidence for the coordinator, not a substitute for its review and merge decision**.
   Workers return edits unreviewed. Start a fresh review after any further edit.

10. **Never open a Claude session solely to watch another one.** Routine
    progress comes from the current client's status and wait tools for the
    worker that owns the work. A read-only health probe is justified only
    when the state itself looks inconsistent or stuck, and is
    **closed immediately afterwards**.
    **Never message an idle session whose prompt cache has gone cold**: it
    re-reads its whole context uncached. Brief a fresh agent or record it on GitHub if authorized.

11. **Checkpoint durably.** Read the relevant issue, PR and latest comments before acting.
    Keep writes in scope. Only for authorized changes, record outcomes there and commit and push completed work.
    Never stop with work only on this Mac (owner, 2026-12-19). Workers push a named branch, no PR;
    the coordinator reviews, opens the PR and merges.
    Preserve unrelated worktrees and files. Never commit secrets or private local state.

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
