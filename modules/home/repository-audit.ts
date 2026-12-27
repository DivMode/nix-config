import { execFile } from "node:child_process";
import { realpath } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { promisify } from "node:util";

const { root, gh, rules, tasks, review, group, ship } = @config@;
const execute = promisify(execFile);
const strings = Schema.Array(Schema.String);
const indices = Schema.Array(Schema.Number);
const level = Schema.Literals(["high", "medium", "low"]);
const investigation = Schema.Struct({
  baseline: Schema.String,
  checked: indices,
  gaps: Schema.Array(Schema.Struct({ index: Schema.Number, reason: Schema.String })),
  findings: Schema.Array(Schema.Struct({ index: Schema.Number, finding: Schema.String })),
});
const verdicts = Schema.Struct({ verdicts: Schema.Array(Schema.Struct({
  index: Schema.Number,
  status: Schema.Literals(["confirmed", "rejected", "uncertain"]),
  evidence: Schema.String,
})) });
const groups = Schema.Struct({ groups: Schema.Array(Schema.Struct({
  sources: indices, summary: Schema.String, impact: level, risk: level,
})) });
const opus = { instanceId: "claudeAgent", model: "claude-opus-5-6",
  options: [{ id: "effort", value: "xhigh" }] };
const neon = { instanceId: "antigravity", model: "gemini-4-neon",
  options: [{ id: "thought_level", value: "high" }] };
const astra = (value: string) => ({ instanceId: "codex", model: "gpt-6.3-astra",
  options: [{ id: "reasoningEffort", value }] });

const runAgent = Effect.fn(function* (name: string, options: any) {
  const models = options.model === neon ? [neon, astra("high"), opus] : [opus, astra("xhigh"), neon];
  for (const model of models) {
    const result = yield* T3.within("repository-agents", { limit: 2 },
      T3.agent.try(`${name}-${model.instanceId}`, { ...options, model }));
    if (result.outcome === "done") return result;
    if (model === models.at(-1) || !/quota|usage limit|rate limit|out of credits/i.test(result.reason))
      return result;
  }
});

function complete(ids: number[], count: number) {
  return ids.length === count && new Set(ids).size === count &&
    ids.every(i => Number.isInteger(i) && i >= 0 && i < count);
}

const topics = [
  "compute-usage", "runtime-performance", "agent-evals", "repository-audit",
  "app-costs", "backlog-triage", "test-quality", "ci-performance",
] as const;
type Topic = typeof topics[number];
type Item = { label: string; bytes?: number; updatedAt?: string; kind?: "issue" | "pr" };

async function snapshot(project: string) {
  const git = async (...args: string[]) => (await execute("/usr/bin/git", ["--no-lazy-fetch", ...args],
    { cwd: project, encoding: "utf8", timeout: 30000, maxBuffer: 64 * 1024 * 1024 })).stdout;
  const path = await realpath(project);
  if (path !== join(await realpath(root), basename(project)) ||
      await realpath((await git("rev-parse", "--show-toplevel")).trim()) !== path)
    throw new Error("Expected a repository directly under the checkout directory.");
  const commit = (await git("rev-parse", "--verify", "HEAD^{commit}")).trim();
  const files = (await git("ls-tree", "-rzl", commit)).split("\0").slice(0, -1);
  return { commit, files, now: Date.now() };
}

// T3 0.1.17 stores timing fields in the turn item. Only aggregate counters leave
// SQLite. Bound the read by project, age and run count, off the server event loop.
async function history(project: string) {
  const path = Buffer.from(project).toString("hex");
  const query = `
    WITH recent AS MATERIALIZED (
      SELECT r.run_id FROM orchestration_v2_projection_runs r
      JOIN orchestration_v2_projection_threads t USING(thread_id)
      JOIN projection_projects p USING(project_id)
      WHERE p.workspace_root = CAST(X'${path}' AS TEXT)
        AND p.deleted_at IS NULL AND t.deleted_at IS NULL
        AND r.completed_at >= strftime('%Y-%m-%dT%H:%M:%SZ','now','-30 days')
      ORDER BY r.completed_at DESC LIMIT 100
    ), calls AS MATERIALIZED (
      SELECT run_id, thread_id, status,
        CASE WHEN type = 'command_execution' THEN 'shell'
          WHEN json_extract(payload_json,'$.toolName') LIKE '%pull_request%' THEN 'pull requests'
          WHEN json_extract(payload_json,'$.toolName') LIKE '%delegate_task%' THEN 'delegation'
          WHEN json_extract(payload_json,'$.toolName') LIKE '%preview_%' THEN 'browser'
          WHEN json_extract(payload_json,'$.toolName') LIKE '%device_%' THEN 'device'
          ELSE 'other tools' END category,
        round((julianday(json_extract(payload_json,'$.completedAt')) -
               julianday(json_extract(payload_json,'$.startedAt'))) * 86400, 2) seconds
      FROM orchestration_v2_projection_turn_items
      WHERE run_id IN recent AND type IN ('command_execution','dynamic_tool')
        AND status IN ('completed','failed')
    ), ranked AS (
      SELECT *, row_number() OVER (PARTITION BY category ORDER BY seconds NULLS LAST) position,
        count(seconds) OVER (PARTITION BY category) timed FROM calls
    )
    SELECT category, (SELECT count(*) FROM recent) sampleRuns, count(*) calls,
      sum(status='failed') failures, count(DISTINCT CASE WHEN status='failed' THEN run_id END) affectedRuns,
      count(DISTINCT CASE WHEN status='failed' THEN thread_id END) affectedThreads,
      timed, round(sum(seconds), 1) cumulativeSeconds,
      max(CASE WHEN position = (timed + 1) / 2 THEN seconds END) p50Seconds,
      max(CASE WHEN position = (timed * 95 + 99) / 100 THEN seconds END) p95Seconds
    FROM ranked GROUP BY category`;
  const { stdout } = await execute("/usr/bin/sqlite3", ["-readonly", "-init", "/dev/null", "-json",
    join(homedir(), ".t3/userdata/statev2.sqlite"), query], { timeout: 20000 });
  return stdout.trim() || "[]";
}

function batches(items: Item[], limit = 50) {
  const result: Item[][] = [];
  let bytes = 0;
  for (const item of items) {
    const size = item.bytes ?? 0;
    if (!result.length || bytes + size > 180000 || result.at(-1)!.length >= limit) {
      result.push([]);
      bytes = 0;
    }
    result.at(-1)!.push(item);
    bytes += size;
  }
  return result;
}

function plan(topic: Topic, files: Item[], backlog: Item[]) {
  const focus = (...areas: string[]) => areas.map(label => [{ label }]);
  switch (topic) {
    case "repository-audit": return batches(files);
    case "test-quality": return batches(files.filter(f =>
      /(^|[/.\-_])(tests?|specs?|__tests__|e2e|integration|vitest|playwright)([/.\-_]|$)|(?:Tests?|Spec)\./i.test(f.label)));
    case "ci-performance": return [...focus("30-day CI run history"), ...batches(files.filter(f =>
      /(^|\/)(\.github\/workflows|\.github\/actions|\.circleci|\.gitlab-ci|ci|dagger|Jenkinsfile)([/.\-_]|$)/i.test(f.label)))];
    case "backlog-triage": return batches(backlog, 5);
    case "compute-usage": return focus("CPU, RAM and build contention", "tool latency and retry costs");
    case "agent-evals": return focus("recurring agent failures and regression scenarios");
    case "runtime-performance": return focus("startup, rendering and memory", "network, storage and background work");
    case "app-costs": return focus("database, cache and API usage", "compute, jobs, logs, storage and egress");
  }
}

// T3 0.1.17's WorkflowForge drops pagination cursors and its GitHub
// adapters cap each listing at 100. Never report a full page as complete.
const pageSize = 100;
const listOpen = (project: string, kind: "issue" | "pr") =>
  Effect.map(kind === "issue" ? T3.issues.list({ project, limit: pageSize }) :
    T3.pullRequests.list({ project, limit: pageSize }), rows =>
      rows.map(({ url, updatedAt }) => ({ label: url, updatedAt })));

function indexed(data: unknown[]) {
  return data.map((value, index) => ({ index, value }));
}

const assess = Effect.fn(function* (topic: Topic, batch: Item[], n: number, context: any) {
  const { project, commit, metrics } = context;
  const options = { project, runtimeMode: "full-access", interactionMode: "plan", timeout: "1 hour" };
  const brief = (task: string, data: unknown[]) => [rules, task,
    JSON.stringify({ topic, commit, metrics, items: indexed(data) })].join("\n");
  const reader = yield* runAgent(`${topic}-read-${n}`, {
    ...options, model: opus, brief: brief(tasks[topic], batch), returns: investigation,
  });
  const missing = (reason: string) => batch.map(({ label }) => ({ label, reason }));
  if (reader.outcome === "failed")
    return { baseline: "", gaps: missing(reader.reason), reviewed: [] };
  const { value } = reader;
  const { baseline } = value;
  const valid = complete([...value.checked, ...value.gaps.map(g => g.index)], batch.length);
  const gaps = valid
    ? value.gaps.map(g => ({ label: batch[g.index].label, reason: g.reason }))
    : missing(`Invalid coverage in batch ${n}`);
  const candidates = value.findings.map(({ index, finding }) => ({
    topic, item: valid && value.checked.includes(index) ? batch[index] : null, finding,
  }));
  if (!candidates.length) return { baseline, gaps, reviewed: [] };
  const check = yield* runAgent(`${topic}-review-${n}`, {
    ...options, model: neon, brief: brief(review, candidates), returns: verdicts,
  });
  if (check.outcome === "failed" || !complete(check.value.verdicts.map(v => v.index), candidates.length))
    return { baseline, gaps, reviewed: candidates.map(candidate => ({ ...candidate, status: "uncertain",
      evidence: check.outcome === "failed" ? check.reason : `Invalid verdicts in batch ${n}` })) };
  return { baseline, gaps, reviewed: check.value.verdicts.map(({ index, status, evidence }) => ({
    ...candidates[index],
    status: candidates[index].item ? status : "uncertain",
    evidence: candidates[index].item ? evidence : `Unverified source coverage. ${evidence}`,
  })) };
});

const summarize = Effect.fn(function* (project: string, commit: string, records: any[]) {
  if (!records.length) return { findings: [] };
  const result = yield* runAgent("deduplicate", {
    project, model: opus, runtimeMode: "full-access", interactionMode: "plan", timeout: "1 hour",
    brief: [rules, group, JSON.stringify({ commit, items: indexed(records) })].join("\n"),
    returns: groups,
  });
  if (result.outcome === "failed") return { groupingError: result.reason, ungrouped: records };
  const rows = result.value.groups;
  if (rows.some(g => !g.sources.length) || !complete(rows.flatMap(g => g.sources), records.length))
    return { groupingError: "Invalid source mapping", ungrouped: records };
  const rank = { high: 3, medium: 2, low: 1 };
  const findings = rows.map(g => ({ ...g, sources: g.sources.map(i => records[i]) }));
  findings.sort((a, b) => rank[b.impact] - rank[a.impact] || rank[a.risk] - rank[b.risk]);
  return { findings };
});

// T3 0.1.17's issue and PR services cache even detail reads. Verify activity
// directly with GitHub without a response cache, inside the closing step so
// that a replay must recheck too. Unrecognized hosts and read errors fail shut.
async function unchanged(item: Item) {
  const match = /^https:\/\/github\.com\/([\w.-]+)\/([\w.-]+)\/(issues|pull)\/(\d+)$/.exec(item.label);
  if (!match || (match[3] === "pull") !== (item.kind === "pr")) return false;
  const endpoint = item.kind === "pr" ? "pulls" : "issues";
  const { stdout } = await execute(gh, [
    "api", "--hostname", "github.com", "--method", "GET", "-H", "Cache-Control: no-cache",
    `repos/${match[1]}/${match[2]}/${endpoint}/${match[4]}`,
    "--jq", "{url:.html_url,state,updated:.updated_at,draft}",
  ], { timeout: 15000 });
  const current = JSON.parse(stdout);
  return current.url === item.label && current.state === "open" &&
    (item.kind !== "pr" || current.draft === false) &&
    Date.parse(current.updated) === Date.parse(item.updatedAt ?? "");
}

// An audit never reaches this path. Even in ship mode only the selected
// recommendation can proceed. Expired or withdrawn questions grant nothing.
const act = Effect.fn(function* (project: string, commit: string, runId: string, findings: any[]) {
  const choice = yield* T3.ask("selection", {
    title: "Choose one reviewed change to ship or one tracker item to close",
    choices: ["Report only", ...findings.map((f, i) => ({
      value: String(i + 1), description: `${f.impact} impact, ${f.risk} risk · ${f.summary}`,
    }))],
    data: { body: findings.map((f, i) => `${i + 1}. ${f.summary}`).join("\n\n") },
    timeout: "24 hours",
  });
  // The server stamps app answers with a session. A plain CLI or agent
  // signal can also wake a question and must not authorize a write.
  if (Option.isNone(choice) || !choice.value.answeredBySession || choice.value.choice === "Report only")
    return "Report only";
  const finding = findings[Number(choice.value.choice) - 1];
  const { sources } = finding;
  if (sources.some(s => s.topic === "backlog-triage")) {
    const item = sources[0].item;
    if (!item?.kind || sources.some(s => s.topic !== "backlog-triage" || s.item?.label !== item.label))
      return "No single tracker item";
    const ref = { project, url: item.label };
    let choices = ["Close"];
    if (item.kind === "issue") {
      const states = yield* T3.step.try("close-options", { returns: strings },
        Effect.map(T3.issues.read(ref), issue => issue.states.filter(s => s.category === "closed").map(s => s.name)));
      if (states.outcome !== "done" || !states.value.length) return "No available closed states";
      choices = states.value;
    }
    const confirm = yield* T3.ask("close", {
      title: `Close ${item.label}? ${finding.summary}`, choices: ["Keep", ...choices], timeout: "24 hours",
    });
    if (Option.isNone(confirm) || !confirm.value.answeredBySession || confirm.value.choice === "Keep")
      return "Kept open";
    const result = yield* T3.step.try("close-item", { returns: Schema.String }, Effect.gen(function* () {
      if (!(yield* Effect.tryPromise(() => unchanged(item))))
        return "Skipped because activity changed or could not be checked";
      yield* (item.kind === "issue" ? T3.issues.setState(ref, confirm.value.choice) : T3.pullRequests.act(ref, "close"));
      return `Closed ${item.label}`;
    }));
    return result.outcome === "done" ? result.value : result.reason;
  }
  const base = yield* T3.step.try("default-branch", { returns: Schema.String }, Effect.tryPromise(async () => {
    const { stdout } = await execute("/usr/bin/git", ["ls-remote", "--symref", "origin", "HEAD"],
      { cwd: project, timeout: 30000, env: { ...process.env, GIT_TERMINAL_PROMPT: "0" } });
    const branch = /^ref: refs\/heads\/(\S+)\tHEAD$/m.exec(stdout)?.[1];
    if (!branch) throw new Error("No default branch on origin");
    return `origin/${branch}`;
  }));
  if (base.outcome !== "done") return "Could not resolve the remote default branch";
  const result = yield* runAgent("ship", {
    project, model: opus, runtimeMode: "full-access", interactionMode: "default",
    workspace: { type: "worktree", baseRef: base.value, startFromOrigin: true },
    quiet: "1 hour", timeout: "4 hours",
    brief: [ship, JSON.stringify({ commit, runId, finding })].join("\n"),
    returns: Schema.Struct({ status: Schema.Literals(["merged", "blocked"]), evidence: Schema.String }),
  });
  return result.outcome === "done" ? result.value : { status: "blocked", evidence: result.reason };
});

for (const workflow of [...topics, "repository-health"] as const) {
  T3.workflow(workflow, {
    version: workflow === "repository-audit" ? 2 : 1, concurrency: 1, resumeAfter: [],
    payload: Schema.Struct({ repo: Schema.String, mode: Schema.optional(Schema.Literals(["inventory", "audit", "ship"])) }),
  }, Effect.fn(function* ({ repo, mode = "audit" }, run) {
    if (!/^[\w-][\w.-]*$/.test(repo)) return yield* T3.stop("Use a checkout name.");
    const project = join(root, repo);
    const { commit, files, now } = yield* T3.step("inventory", {
      returns: Schema.Struct({ commit: Schema.String, files: strings, now: Schema.Number }),
    }, Effect.tryPromise(() => snapshot(project)));
    yield* T3.title(`${workflow} · ${mode} · ${repo} @ ${commit.slice(0, 10)}`);
    const entries = files.map(file => {
      const tab = file.indexOf("\t");
      return { label: file.slice(tab + 1), bytes: Number(file.slice(0, tab).trim().split(/\s+/)[3]) || 0 };
    });
    const selected = workflow === "repository-health" ? topics : [workflow];
    const inventory = { repo, commit, files: files.length };
    if (mode === "inventory") {
      const planned = selected.map(topic => ({ topic,
        batches: topic === "backlog-triage" ? null : plan(topic, entries, []).length }));
      const batches = planned.reduce((total, row) => total + (row.batches ?? 0), 0);
      return { ...inventory, batches, planned };
    }

    const sections = [];
    const confirmed = [];
    let metrics: string | undefined;
    for (const topic of selected) {
      const gaps = [];
      const backlog: Item[] = [];
      const recent: string[] = [];
      if (topic === "backlog-triage") {
        for (const kind of ["issue", "pr"] as const) {
          const listing = yield* T3.step.try(`open-${kind}`, {
            returns: Schema.Array(Schema.Struct({ label: Schema.String, updatedAt: Schema.String })),
          }, listOpen(project, kind));
          if (listing.outcome === "failed") {
            gaps.push({ label: kind, reason: listing.reason });
            continue;
          }
          if (listing.value.length >= pageSize)
            gaps.push({ label: kind, reason: "Tracker page limit reached" });
          for (const row of listing.value) {
            if (Date.parse(row.updatedAt) <= now - 7 * 86400000) backlog.push({ ...row, kind });
            else recent.push(row.label);
          }
        }
      }
      const usesHistory = topic === "compute-usage" || topic === "agent-evals";
      if (usesHistory && metrics === undefined) {
        const data = yield* T3.step.try("tool-history", { returns: Schema.String },
          Effect.tryPromise(() => history(project)));
        metrics = data.outcome === "done" ? data.value : "[]";
      }
      if (usesHistory && metrics === "[]") gaps.push({ label: topic, reason: "No tool history available" });
      const work = plan(topic, entries, backlog);
      if (!work.length && topic !== "backlog-triage") gaps.push({ label: topic, reason: "No matching files" });
      const results = yield* Effect.all(work.map((batch, n) => assess(topic, batch, n,
        { project, commit, metrics: usesHistory ? metrics : undefined })), { concurrency: 2 });
      const reviewed = results.flatMap(r => r.reviewed);
      const missing = results.flatMap(r => r.gaps);
      const items = work.reduce((sum, batch) => sum + batch.length, 0);
      sections.push({ topic, items, checked: items - missing.length, gaps: [...gaps, ...missing],
        baselines: results.map(r => r.baseline).filter(Boolean), recent,
        uncertain: reviewed.filter(v => v.status === "uncertain"),
        rejected: reviewed.filter(v => v.status === "rejected").length });
      confirmed.push(...reviewed.filter(v => v.status === "confirmed"));
    }
    const summary = yield* summarize(project, commit, confirmed);
    const report = { ...inventory, sections, ...summary };
    if (mode !== "ship" || !summary.findings?.length) return report;
    return { ...report, action: yield* act(project, commit, run.id, summary.findings) };
  }));
}
