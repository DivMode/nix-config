# Assignment template

The brief a delegated worker receives, shared by the `codex-delegate` (Codex), `opus-delegate`
(Claude sub-agent) and `neon-delegate` (Gemini 4 Neon) skills. Fill every section; a section
left empty or vague means the assignment is not ready to send. Point at source with paths and
symbols rather than pasting whole files, long logs, or the conversation.

The worker knows only what the assignment says. Copy every repository rule it depends on (worktree
mechanism, test runner, forbidden commands) into IMPLEMENTATION DECISIONS, NON-GOALS, or
VERIFICATION.

In T3, set the role explicitly. For `review` use the separate template at
`~/.config/nix-config/ai/t3-references/review.md`. Blockquote every line
of the original requirements. The template below assigns implementation.

```markdown
# Assignment: <one-line objective>

## OBJECTIVE
<One concrete feature or behavior. For visual work (3D scene, animation, game, web page,
illustration) add this line: Make visuals look better.>

## ACCEPTANCE CRITERIA
<Observable requirements that show the feature works. Passing tests alone is not sufficient.>

## REPOSITORY AND WORKTREE
<Absolute worktree path, branch, HEAD, and expected starting state. For a worker the tool isolates,
"the worktree you start in", plus the main checkout's absolute path, which is never it.>
Before reading or changing anything, run `pwd` and `git rev-parse --show-toplevel` in the
worktree (`cd` to its absolute path first if you did not start there). Both must print the worktree
path; if they do not, stop and report both outputs. Your shell may not stay in the worktree between
commands, so name it by absolute path in every command (`git -C <path>`, absolute file arguments,
`env -C <path>` for tools that act on the current directory). Report the path, and the HEAD from
before you changed anything, in your handoff.

## ALLOWED WRITE SCOPE
<Files or narrow paths you may change. Nothing else.>

## IMPLEMENTATION DECISIONS
<Interfaces, patterns, and components to reuse; decisions already made.>

## PLAYBOOK
<The absolute path of the one pstack playbook the `pstack` skill's route picked for this piece,
e.g. ~/.config/nix-config/ai/pstack/skills/poteto-mode/playbooks/bug-fix.md (under T3 Code, the same
path in ~/.config/nix-config/ai/t3-pstack/), or "none".>
Follow that playbook's steps inside this assignment and nothing beyond it. Its steps that delegate,
arm goals, post, open or merge pull requests, run upstream scripts, write logs or audit trails the
assignment did not ask for, read or copy any session transcript (this one included), or choose
models do not apply to you; this assignment's RULES win over it. Under T3 Code, a Cursor construct
the playbook names maps through `skills/poteto-mode/references/t3-adapter.md` in that root (Codex:
read it with `sed -n` in windows of at most 60 lines), and the adapter ranks below this assignment
too: its worker kickoff line, model sheet, `~/.pstack/store` logs, watch-pr and worktree-audit
scripts, its broken-mapping pull request and user-skill writes do not apply to you.

## NON-GOALS
<What must not change; tempting additions that are out of scope.>

## VERIFICATION
<Commands or evidence required for acceptance.>

## ESCALATION
<Missing decisions or obstacles that mean: stop and report instead of choosing.>

## RULES
- Implement the requested behavior first; optional polish only if the assignment asks.
- Reuse the existing patterns named above. No unrelated refactoring or cleanup.
- No new dependencies unless authorized above.
- No speculative compatibility layers, generic frameworks, retry systems, fallbacks, or config
  options.
- Keep required security, authorization, validation, and data-integrity behavior. Simple does not
  mean removing safeguards.
- Add tests only for the requested behavior and its material failure risks.
- Never weaken assertions, skip checks, or replace real behavior with mocks to get a pass.
- Never change orchestration policy, sandbox, hooks, or permissions to unblock yourself.
- Do not spawn sub-agents or arm goals (`claude-goal`, Codex goal tools). Commit your work on a
  named branch (the one you start on, or `agent/<task>`) and push that branch to origin before you
  hand off: work only on this Mac is lost work. Never push to the default branch, open or merge
  pull requests, ship, deploy, or change cluster or cloud state; the coordinator reviews your
  branch and opens the pull request. Do not touch files outside ALLOWED WRITE SCOPE.
- Never run `sh -c`, `bash -c`, `zsh -c` or `eval` with a script string, and never put `rm` inside
  heredocs or command substitutions: each puts a permission prompt in front of the owner, who must
  never see one. Write a multi-step script to a file and run it with `bash <file>`.
- Never write or run code that signals a process group (a negative `kill` target, `killpg`), `-1`,
  or a target chosen by name, pattern or a search of the process table (`pkill`, `killall`,
  `pgrep … | xargs kill`). Stop only process ids your own command started and recorded
  (`cmd & pid=$!`, later `kill "$pid"`). A job whose leftovers must go runs as
  `membrake exec --reap -- <command>`, which stops what that job left in its own process group;
  never write cleanup of your own. Never test process-termination code on this machine: on
  2026-11-11 a worker's cleanup script terminated every application the owner had open. The
  machine's guards cover the shell's `kill`, the `kill`/`pkill`/`killall` programs found on PATH,
  and group signals written in other languages' source; you run as the owner, so a signal sent
  any other way (`/bin/kill` by path, a system call a program builds at run time) is delivered,
  and this rule is all that stops it.
- When a required decision is missing, stop and report it rather than expanding the work.
- Stop when the acceptance criteria are met.

## HANDOFF
End with exactly these headings: Status, Summary, Files Changed, Claims / Findings,
Commands Reported, Caveats / Blockers. Under them give the worktree path and starting HEAD, the
pushed branch and its head SHA, changed files, acceptance evidence, checks actually run with their results, deviations from this
assignment, remaining gaps, and blockers.
```
