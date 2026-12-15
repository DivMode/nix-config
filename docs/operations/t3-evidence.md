# Opt-in T3 evidence pilot

## Checkpoint, 2026-12-14

T3 Code 0.1.16 reported Workflows off. The default definitions directory was
absent and the read-only inventory counted zero runs, triggers, hooks and store
entries. The host had a saved copy of its unlocked model default. Changing the
policy file alone takes effect at server startup. Keep active sessions intact.

Use the existing pstack route, a single native PR watch and a manually started
T3 workflow. The workflow only evaluates independent records. It cannot start
agents, dispatch CI or change a PR. A worker reply and a merged PR are both
events requiring another observation of the original outcome.

The read-only references are Theo's [tstack](https://github.com/t3dotgg/tstack/tree/b4260d887cf22bd26617cdf86847138577d46414)
and T3's [workflow skill](https://github.com/pingdotgg/t3code/blob/v0.1.16/skills/t3-workflows/SKILL.md).
Review the selected files and validate the running server version again before
moving either pin. Only pstack is discoverable as a skill.

## Host activation

On the target host check `server-runtime.json` for version 0.1.16, the service
environment for a `T3CODE_WORKFLOWS` override, and `~/.t3/workflows` for prior
definitions. Inspect existing runs, triggers, hooks and store entries without
printing secrets. Stop on an override, unrelated definitions or unfinished
work. Only then opt in with `t3Code.gateEvidence = true;` in the ignored
`local.nix` and use the normal rebuild after review.

Home Manager links one immutable directory. After verifying the link it
seeds `workflowsEnabled` only on first opt-in and only if absent. A receipt
in T3 userdata preserves later Labs choices even when T3 drops the field on
opt-out. Both settings migrations exchange files atomically and compare
the displaced bytes to detect a concurrent save. A conflict stops activation
and retains the competing data. First enablement also requires a successful
read from the running workflow service. Removing the opt-in removes the definitions, so first
finish any live runs and check the saved Labs choice before adding files.
No server restart. Verify `~/.t3/bin/t3 workflow list --json` and the server's
registration log. Never test on the host by launching a run.

## Evidence contract

`gate-evidence@1` has no triggers. The lead alone starts a run, keyed
`<objective>/<revision>`. Use a stable lower-case slug and a full head SHA.
T3 journals the goal and checkpoints. A duplicate key returns the original
run, including a blocked one. A new revision needs new proof. Respect holds
across revisions. Never invent a key to clear a block.

The lead signals `turn` and then `pr` after the corresponding events, with
JSON `null` and stable signal ids. It owns the sole PR watch. Before **each**
signal, a separate trusted observer must publish a fresh JSON snapshot to
`gate-proof/<objective>` with `t3 workflow store set`. Only the observer
collects evidence. Neither worker replies nor signals supply results. T3
store writers share trust. There is no writer authentication per key, so
keep this pilot on disposable data unless that boundary is independently
secured. Do not grant an implementation worker write access to the feed.

- Include `objective`, current `head`, workflow run id `run`, `stage` (`turn` or
  `pr`), current `holds`, `source: "actions"`, `verified`, `representative`,
  `window` (UTC epoch milliseconds, half-open), `population` and `runs`.
  The observer must reconcile every page, identify the comparable organic
  population and record exclusions separately. Never certify missing, stale,
  truncated, ambiguous or selectively green data. A count alone cannot
  establish representativeness.
- Use one row per full PR gate, including failed first attempts. Join the
  listing to the completed **attempt 1** record and all its jobs by id and
  head. Use that attempt's `updated_at` minus run `created_at` (queue included).
  A rerun can change the listing. The last executed job supplies a lower
  bound. Normalize database lane names to the five distinct names below.
  Include every job, including skips, and the original job count. Separate
  differing executed scopes and regimes, partial runs, pushes, reuse,
  cancellations, unfinished runs and reruns.
- Each check needs at least 40 distinct verified comparable runs. Nearest
  rank p50 must be below 120 s and p95 below 180 s. Both stages must pass.
  The verifier has five seconds and each wake has 24 hours. Failure stops
  with a reason and a blocked tag. There are no automatic retries. A stopped
  run leaves the original objective unresolved. Only a completed run with
  `outcome: "achieved"` proves the supplied cohort, never merge authority.

## Disposable behavior checks

Use a new empty T3 home and the installed 0.1.16 runtime isolated from
external traffic, real projects and provider binaries. Link the output of
`checks.aarch64-darwin.t3-workflows` as its workflows directory. Use only that
home for all commands below. Here is the input for the successful fixture.

```json
{"objective":"pass","revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","holds":[],"regime":"current","scope":["api","browser","cutover-ordering","plan","static","unit","workers","workers-api-parallel"],"window":[1000,200000]}
```

Start with `t3 workflow start gate-evidence --input "$goal" --key "$key" --json`.
In the observer's disposable fixture, set the metadata above, both attestations
true, holds empty and population 40. For ids 1 through 40 expand this row with
one job per scope name, matching each row's id and head. Include a failed row
with a failed job. All times below are milliseconds.

```json
{"id":1,"head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","createdMs":10000,"updatedMs":110000,"path":".github/workflows/gate.yml","event":"pull_request","regime":"current","attempt":1,"status":"completed","conclusion":"failure","jobCount":8,"jobs":[{"runId":1,"head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","attempt":1,"name":"api","conclusion":"failure","completedMs":109000}]}
```

Signal with `t3 workflow signal null --run "$id" --wait "$stage" --id "$id-$stage"`.
Inspect `t3 workflow show "$id" --json`. Restart only the disposable server
between stages. Repeat the start before and after restart and after completion.

| Fixture | Observed on 0.1.16 |
| --- | --- |
| Same key, new PR snapshot with updatedMs 120000 | One run, one attempt per step, p50 and p95 both 100 s then 110 s |
| Arbitrary key or original hold | Stopped before waiting |
| Success claim without proof | Signal rejected, null wake stopped on missing evidence |
| Observer hold or one sample | Stopped at turn |
| Different head or stale turn record | Stopped at PR |
| Three PR rows with updatedMs 190000 | Stopped at p95 of exactly 180 s |

The isolated replay had one completed and eight stopped runs, zero agent
steps, triggers or hooks. The Rust tests additionally check per-job joins,
window boundaries, strict p50, failed attempts, incomplete cohorts and
unordered job scopes with duplicate names rejected.
Neon high remains an unverified review pilot after a quota failure. The
rollout's separate Astra high review was explicitly assigned.
