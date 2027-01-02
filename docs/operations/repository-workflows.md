# Repository workflows

On the Studio, open **Workflows** in T3 Code and start one of the following
with a registered checkout name, for example `{"repo":"nix-config"}`.
The default is read-only. File audits and combined health use the fetched
default branch (`origin/HEAD`, falling back to `origin/main`) when available.
Other workflows and checkouts without either reference use local HEAD.
Fetch first or supply `revision` with
a full commit ID. The workflow never switches branches or reads local edits.

| Workflow | What it checks |
| --- | --- |
| `compute-usage` | Build contention, agent tool latency, retries and wasted work |
| `runtime-performance` | Startup, rendering, memory, network, storage and background work |
| `agent-evals` | Recurring failures and reproducible regression cases for existing runners |
| `repository-audit` | Tracked files, including tests, for bugs and unnecessary code |
| `app-costs` | Database, API, job, storage and traffic costs |
| `backlog-triage` | Open issues and PRs, protecting items updated within seven days |
| `test-quality` | Test files matched by name, regressions, flaky checks and redundant coverage |
| `ci-performance` | Pipeline definitions, queues, critical paths and runner time |
| `repository-health` | All eight assessments at one commit, with a single ranked report |
| `repository-inventory` | Preview a workflow's scope immediately, even while that audit runs |
| `repository-recovery` | Finish grouping saved records independently of the original audit queue |

## Start small

Start `repository-inventory` with `{"repo":"nix-config","workflow":"test-quality"}`.
It uses the same planner as `mode: "inventory"` on the audit itself, with
its own queue. Both read prior report metadata without launching agents or
querying tool history or trackers. The backlog count stays unknown until the
audit. There are no schedules or event triggers.

Up to two runs of each workflow can proceed at once. Each audit processes
up to four batches in parallel. Investigations, independent reviews, grouping
and approved implementation share eight agent slots across all workflows.
One batch holds its slot through review. Two audits can each use four slots,
with no reservation per repo. T3 admits new requests in order, giving
resumed runs priority when reclaiming their slots.
Membrake manages local memory pressure separately.

Existing reservations keep their previous limits until released. A run
started under a one-run limit can still block a second run of that workflow
until it ends. Version 4 retains two parallel batches and queues each agent
attempt separately to preserve its recorded step order.

Unless a run [asks for Opus](#run-on-opus), every new agent uses the shared
GPT-6.3 Astra defaults for investigation, independent review, grouping and
approved implementation. These select Extra High reasoning at normal speed,
even if the initiating chat runs faster.
Existing turns keep their settings. Runs in progress reuse recorded results
and retain their step names, retry conditions and queue order. A legacy
review step ending in `-antigravity` uses that name to find earlier results.
Its next fresh agent receives the same Astra settings as a new run.
New shipping briefs end with the current target for work and review. It
supersedes any older model or fallback named in the local template.

Open the run in **Workflows** to see what each thread is doing. The server
records the inventory first. The combined assessment then visits the topics
in table order. Each batch starts a fresh investigation thread. If it finds
candidates, separate threads on the same model challenge them. On Astra, a
failed review leaves a gap and marks its findings uncertain. New runs never
switch providers.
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

## Run on Opus

Add `"opus":true` to start any assessment, or `repository-health`, on Claude
Opus 5.6 with Extra High reasoning at normal speed, for example
`{"repo":"nix-config","opus":true}`. Investigation, independent review and
grouping then all use Opus. Nothing falls back to another model. The choice
belongs to that run and changes no default.

A failed Opus agent pauses the run instead of leaving a gap. Resume it once
the cause is gone, such as a usage limit. Finished batches stay in the
journal and only unfinished ones run again. Up to four batches run at once,
and each one that failed can pause the run again, so resume until it continues.

Opus runs are read-only: `opus` with `"mode":"ship"` stops before any work.
`repository-recovery` has no Opus option. It ignores the field and uses Astra.

## Continue a large audit

Read-only file and test audits automatically compare against an ancestor
covered by a completed report for that checkout and topic. The first audit
is full. A delta advances coverage only when its starting commit was already
covered. Inventories, partial reports and unrelated branches do not count.
Recovering a recovery can lose the original range in older reports, so
only a direct recovery of the original audit can advance coverage.
Combined health selects each file topic independently. The remaining topics
retain their full scope, including all CI definitions.

Use `full: true` to recheck every file, or `since` with a full commit ID for
an explicit range on a standalone read-only file or test audit. Shipping
always uses a full pass. The result lists changed paths including deletions
for standalone audits. Only files present at the new revision can be checked.
Recheck behavior affected by dependency changes even when a test is unchanged.

Repository audits check every Gradle wrapper JAR, including unchanged files.
Test and CI scans apply the same check to wrappers matching their file rules.
They report `artifacts` separately from reviewed source. A known
[published wrapper digest](https://gradle.org/release-checksums/)
verifies the exact bytes without executing them. The known digests are those
of Gradle 9.5.0 to 9.6.1 and 9.9.0 to 9.9.4. A match proves only that Gradle
published the JAR. It does not check that the JAR's version matches the
distribution selected in `gradle-wrapper.properties`. An unknown wrapper leaves
a gap and blocks shipping. Check the published digest before adding a version.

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

For a completed report with `sections` and `ungrouped` records attached
to individual items, start `repository-recovery`
with the checkout in `repo`, the original workflow name in `workflow`
and the original run ID in `recoverRun`. This leaves the original workflow's
run slot free for the next audit. Older in-flight runs keep their step order.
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
