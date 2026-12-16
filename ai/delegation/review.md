# Assignment: Independent read-only review of <revision>

## REPOSITORY AND WORKTREE
Expected absolute root, branch, HEAD and revision under review
<absolute root, branch, HEAD, tree or commit>

Before reading files run `pwd` and `git rev-parse --show-toplevel`.
Both must match the expected absolute path. Stop on any mismatch.
Inspect the full diff with `git diff <base> <revision>` and check
`git status --short --untracked-files=all` for omitted changes.

## ALLOWED WRITE SCOPE
None.

## ORIGINAL REQUIREMENT
> <Original requirements and holds, with every line quoted>

## VERIFICATION
<Applicable repository rules, acceptance evidence, unresolved objections>
Check necessity, correctness and safety against the real call paths.
Report missing evidence. No builds, tests or other heavy commands.
No edits, commits, pushes, external calls, deployment or process signals.
Never run `op`, access `~/.config/op/`, set or unset `OP_*`, use paid keys,
set `GEMINI_API_KEY`, `AGY_ADC_AUTH` or cloud credentials, or bypass hooks.
No shell command strings via `-c` or `eval`. No deletion, delegation, goals,
playbook routing or transcript access.

## HANDOFF
Return APPROVE or CHANGES for the exact revision with the root and HEAD,
checks performed and any gaps. For each finding cite a file and line,
the real producer or caller, impact and smallest correction.
