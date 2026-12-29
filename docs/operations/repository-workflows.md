# Repository workflows

On the Studio, open **Workflows** in T3 Code and start one of the following
with a registered checkout name, for example `{"repo":"nix-config"}`.
The default is a read-only audit of the local committed HEAD. Check the
reported commit before acting on an old checkout. Uncommitted edits and
other worktrees are outside the snapshot. Supply `revision` with a full commit
ID to use a fetched revision without switching the checkout.

| Workflow | What it checks |
| --- | --- |
| `compute-usage` | Build contention, agent tool latency, retries and wasted work |
| `runtime-performance` | Startup, rendering, memory, network, storage and background work |
| `agent-evals` | Recurring failures and reproducible regression cases for existing runners |
| `repository-audit` | Every tracked file, including tests, for bugs and unnecessary code |
| `app-costs` | Database, API, job, storage and traffic costs |
| `backlog-triage` | Open issues and PRs, protecting items updated within seven days |
| `test-quality` | Test files matched by name, regressions, flaky checks and redundant coverage |
| `ci-performance` | Pipeline definitions, queues, critical paths and runner time |
| `repository-health` | All eight assessments at one commit, with a single ranked report |

## Start small

Use `{"repo":"nix-config","mode":"inventory"}` to preview the number of
investigation batches without launching agents or querying history or
trackers. The backlog count stays unknown until the audit. A full health
run can use many agent turns. All nine share two workflow agent slots.
There are no schedules or event triggers.

Every new agent uses the shared GPT-6.3 Astra defaults for investigation,
independent review, grouping and approved implementation. These select
Extra High reasoning at normal speed, even if the initiating chat runs faster.
Existing turns keep their settings. Runs in progress reuse recorded results
and retain their step names, retry conditions and queue order. A legacy
review step ending in `-antigravity` uses that name to find earlier results.
Its next fresh agent receives the same Astra settings as a new run.
New shipping briefs end with the current target for work and review. It
supersedes any older model or fallback named in the local template.

Open the run in **Workflows** to see what each thread is doing. The server
records the inventory first. The combined assessment then visits the topics
in table order. Each batch starts a fresh investigation thread. If it finds
candidates, separate Astra threads challenge them. A failed review leaves
a gap and marks its findings uncertain. New runs never switch providers.
Grouping threads combine confirmed evidence into the report. A run waiting
on an agent or a free slot continues automatically, even after the chat ends.

Inspect gaps, uncertain claims and supporting evidence in the run result.
Coverage is agent-reported. Plan mode and read-only instructions guide
full-access agents without providing OS isolation.

Compute and evals sample up to 1,000 finished runs, including failures, evenly by position over
190 days. The aggregates separate the last 30 days from the older sample
and give both the eligible count and the sampled count for each period.
Summed durations can overlap. They
do not measure CPU use. No command text, tool arguments or transcripts
are copied from the database. Missing metrics are flagged. T3 0.1.17
exposes only a first page per tracker. A full page of 100 is flagged as
potentially incomplete.

## Continue a large audit

Use `since` with the full commit from a previous file or test report for a
read-only audit of changed files. The result lists changed paths, including
deletions. Only files present at the new revision can be checked. A change
to a dependency can invalidate an older finding in an unchanged file, so
recheck the affected behavior before acting. For a full audit omit `since`.

Each grouping step fits at most 40 records and budgets 90,000 characters
including instructions. The report ranks the combined groups. Related
findings across batches can still overlap. Never add their savings together.
Review gaps mark the report incomplete and block shipping. The result
retains rejected findings and evidence alongside uncertain ones.

If a grouping agent fails, resume the paused run. Earlier batches stay in
the journal. Cancellation is final. For a cancelled combined assessment,
start the unfinished topics individually with a new key for each and the
same `revision` if the results should cover the original commit. A partial
topic starts from the beginning. Each standalone run has its own report.

For an older completed run with an `ungrouped` result, start
the same workflow with `repo` and `recoverRun` set to the original run ID.
Recovery reads only the prior report for that checkout and workflow and
groups it at its original revision. It cannot ship. An oversized record
stays in `ungrouped` with its evidence. The other batches continue and the
report is marked incomplete. Recovery keeps any groups already finished.

## Act on a finding

Start with `"mode":"ship"` to add a choice in **Needs you** after the same
review. Select one change for the normal worktree, verification, independent
review and merge process, or choose **Report only**. Tracker closures require
a second confirmation of the specific URL and an unchanged activity time
from GitHub. Other hosts and failed reads leave the item open.
Only answers from the app count. Withdrawing or leaving a question unanswered
for 24 hours grants no action. The workflow grants no permission to spend,
use paid keys or build custom test infrastructure.

Home Manager installs the definitions from
[`repository-audit.ts`](../../modules/home/repository-audit.ts) with the
Studio's non-secret instructions from `repositoryAudit` in local.nix.
See [the example layout](../../local.example.nix). Before changing a live
definition, check for unfinished runs, keep any version they use and bump
the changed workflow version. Rebuild to install it.
