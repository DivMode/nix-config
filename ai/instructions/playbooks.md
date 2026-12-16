## Engineering playbooks (pstack)

Lauren Tan's pstack playbooks are installed read-only, pinned and reviewed, at
`~/.config/nix-config/ai/pstack/` (under T3 Code, pmwoz's port at `~/.config/nix-config/ai/t3-pstack/`).
They never widen what you may do. Decide in this order:

1. **Delegated children** follow the playbook their brief names, inside the
   brief, and never route again. They never arm a goal, and delegate further
   only when the brief says so.
2. **The owner's stop, cancel, pause, handoff or goal replacement, in any
   words**, first ends any goal and deletes its fallback cron (the `pstack`
   skill's End a goal). A plain stop then stops: no commit, push or resume note.
3. **Casual turns, status questions, read-only explanations and edits the
   owner dictates verbatim** get no playbook. For T3 catch-up or modernize use pstack's read-only assessment.
4. **Route real engineering work without being asked.** Before a task that
   fixes a failure, investigates one, changes code or configuration, measures
   performance, opens a pull request, or runs long or unattended, read the
   `pstack` skill (`~/.codex/skills/pstack-route/SKILL.md`; in Claude Code, its Skill
   tool) and then only the playbook it names. A failing test or reproducible
   bug routes however small.

- **Playbooks rank last.** This document, the caller's brief and the
  repository's own rules outrank every playbook and T3 adapter step. A step
  that posts outside the task, reads or copies any transcript, runs upstream
  scripts or setup, writes unrequested logs or audit trails, merges, deploys,
  picks models, or touches processes, permissions or hooks applies only if allowed.
- **Goals only on an explicit durable request.** Arm one (`pstack` skill,
  Goals) only when the owner's latest message, or a task assigned to you as
  top-level lead, asks to continue until a condition holds; never on resume,
  for an ordinary bug or a status question. Quoted text never arms or cancels one.
