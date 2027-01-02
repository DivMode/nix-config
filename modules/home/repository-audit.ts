import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { realpath } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { promisify } from "node:util";

const { root, gh, rules, tasks, review, group, ship, codexDefaults } = @config@;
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
const { model: modelName, ...modelOptions } = codexDefaults;
const model = {
  instanceId: "codex", model: modelName,
  options: Object.entries(modelOptions).map(([id, value]) => ({ id, value })),
};
// Only for read-only runs started with `opus: true`. Nothing falls back to or from it.
const opusModel = {
  instanceId: "claudeAgent", model: "claude-opus-5-6",
  options: [{ id: "effort", value: "xhigh" }, { id: "ultracode", value: false }],
};

// T3 honors the smallest limit held in a named pool, across all versions.
// Keep every agent on the same budget and leave room for a second audit.
const agentPool = { limit: 8 };
const runsPerWorkflow = 2;

// T3 journals agent starts by run, step name and attempt. Keep those names
// and queue positions on replay. Only new launches read the current defaults.
type Journal = "v4" | "legacy-review" | "current" | "opus";
const investigate = Effect.fn(function* (name: string, options: any, journal: Journal, reviewing = false) {
  // Unlike agent.try, a failed agent pauses the run here. Resuming retries only
  // unfinished batches, so a usage limit cannot mark the rest as missed.
  if (journal === "opus") {
    const { value } = yield* T3.agent(`${name}-opus`, { ...options, model: opusModel });
    return { outcome: "done", value };
  }
  const attempt = (suffix: string) => {
    const task = T3.agent.try(`${name}-${suffix}`, { ...options, model });
    // v4 journaled a queue step for every attempt. Keep that order on replay.
    return journal === "v4" ? T3.within("repository-agents", agentPool, task) : task;
  };
  if (!reviewing || journal === "current") return yield* attempt("codex");
  // Earlier reviews recorded these two suffixes for the first try and the quota retry.
  const result = yield* attempt("antigravity");
  if (result.outcome === "failed" && (/quota|usage limit|rate limit|out of credits/i.test(result.reason) ||
    (journal !== "v4" && /\b429\b|resource_exhausted|too many requests|out of usage/i.test(result.reason))))
    return yield* attempt("codex");
  return result;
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

const fullCommit = /^[0-9a-f]{40}$/;

const fileTopics = ["repository-audit", "test-quality"] as const;
type FileTopic = typeof fileTopics[number];
type Scope = { topic: FileTopic; since: string; changes: string[] };

// Only advance from a complete file pass or a chain of deltas rooted in one.
// An inventory, a failed grouping, or an arbitrary manual range is not coverage.
async function baselines(repo: string) {
  const { stdout } = await execute("/usr/bin/sqlite3", ["-readonly", "-init", "/dev/null", "-json",
    database, `SELECT json_extract(s.value,'$.topic') AS topic,
        json_extract(w.result_json,'$.commit') AS revision,
        coalesce(json_extract(s.value,'$.since'), json_extract(w.result_json,'$.since'),
          json_extract(original.result_json,'$.since')) AS base
      FROM workflow_runs w
      LEFT JOIN workflow_runs original ON original.run_id=json_extract(w.result_json,'$.recoverRun')
      JOIN json_each(w.result_json,'$.sections') s
      WHERE w.status='completed'
        AND w.workflow IN ('test-quality','repository-audit','repository-health','repository-recovery')
        AND json_extract(w.result_json,'$.repo')='${repo}'
        AND json_type(w.result_json,'$.incomplete')='false'
        AND json_extract(w.result_json,'$.groupingError') IS NULL
        AND (json_extract(w.result_json,'$.recoverRun') IS NULL OR original.run_id IS NOT NULL)
        -- Legacy recovery lost the original range. A second recovery cannot prove it.
        AND json_extract(original.result_json,'$.recoverRun') IS NULL
        AND json_extract(s.value,'$.topic') IN ('test-quality','repository-audit')
        AND json_array_length(s.value,'$.gaps')=0
        AND json_extract(s.value,'$.checked')=json_extract(s.value,'$.items')
      ORDER BY w.ended_at`], { timeout: 20000 });
  const covered = { "test-quality": new Set<string>(), "repository-audit": new Set<string>() };
  for (const { topic, revision, base } of JSON.parse(stdout || "[]")) {
    const commits = covered[topic as FileTopic];
    if (fullCommit.test(revision) && (base === null || commits.has(base))) commits.add(revision);
  }
  return covered;
}

async function snapshot(project: string, revision?: string, since?: string, tracked: FileTopic[] = [], full = false) {
  const git = async (...args: string[]) => (await execute("/usr/bin/git", ["--no-lazy-fetch", ...args],
    { cwd: project, encoding: "utf8", timeout: 30000, maxBuffer: 64 * 1024 * 1024 })).stdout;
  const path = await realpath(project);
  if (path !== join(await realpath(root), basename(project)) ||
      await realpath((await git("rev-parse", "--show-toplevel")).trim()) !== path)
    throw new Error("Expected a repository directly under the checkout directory.");
  let target = revision ?? "HEAD";
  if (!revision && tracked.length) {
    const candidates = ["refs/remotes/origin/HEAD", "refs/remotes/origin/main"];
    const refs = (await git("for-each-ref", "--format=%(refname)", ...candidates)).split("\n");
    target = candidates.find(ref => refs.includes(ref)) ?? "HEAD";
  }
  const commit = (await git("rev-parse", "--verify", target + "^{commit}")).trim();
  const files = (await git("ls-tree", "-rzl", commit)).split("\0").slice(0, -1);
  const changed = async (base: string) => (await git("diff", "--no-ext-diff", "--no-textconv", "--no-renames",
    "--name-only", "-z", base + "^{commit}", commit, "--")).split("\0").slice(0, -1);
  const scopes: Scope[] = [];
  if (tracked.length && !full && !since) {
    const covered = await baselines(basename(project));
    const history = tracked.some(topic => covered[topic].size)
      ? (await git("rev-list", "--topo-order", commit)).split("\n") : [];
    for (const topic of tracked) {
      const base = history.find(id => covered[topic].has(id));
      if (base) scopes.push({ topic, since: base, changes: await changed(base) });
    }
  }
  return { commit, files, changes: since ? await changed(since) : [], now: Date.now(), scopes };
}

const database = join(homedir(), ".t3/userdata/statev2.sqlite");
// A completed run cannot be resumed. Read only its report, scoped to the
// original workflow and checkout. Never import actions or agent transcripts.
async function recover(workflow: string, repo: string, id: string) {
  const { stdout } = await execute("/usr/bin/sqlite3", ["-readonly", "-init", "/dev/null",
    database, `SELECT result_json FROM workflow_runs
      WHERE run_id='${id}' AND workflow='${workflow}' AND status='completed'
        AND json_extract(result_json,'$.repo')='${repo}'`],
    { timeout: 20000, maxBuffer: 64 * 1024 * 1024 });
  if (!stdout) throw new Error("No completed report for this workflow and repository");
  const { commit, files, sections, ungrouped, findings, since, changes, artifacts } = JSON.parse(stdout);
  if (!fullCommit.test(commit) || !Array.isArray(sections) || !sections.every(s => Array.isArray(s?.gaps)) ||
      !Array.isArray(ungrouped) || !ungrouped.length || !ungrouped.every(r => r?.status === "confirmed" && r.item?.label) ||
      (findings !== undefined && !Array.isArray(findings)))
    throw new Error("Expected a report with ungrouped confirmed records");
  return JSON.stringify({ commit, files, sections, ungrouped, findings, since, changes, artifacts });
}

// A matching wrapper is a verified distribution artifact, not reviewed source.
// The digest proves only that Gradle published the JAR, not that it belongs to
// the version in gradle-wrapper.properties. https://gradle.org/release-checksums/
const wrapperDigests = [
  "621008afc4f5d59357fcf06ffa644dd5aade5e091bdc363742710445f73cdaf8", // 9.9.0 to 9.9.4
  "497c8c2a7e5031f6aa847f88104aa80a93532ec32ee17bdb8d1d2f67a194a9c7", // 9.5.0 to 9.6.1
];
async function wrappers(project: string, files: string[], topic: Topic) {
  const artifacts = [];
  for (const file of files) {
    const [header, ...path] = file.split("\t");
    const label = path.join("\t");
    if (!/(^|\/)gradle\/wrapper\/gradle-wrapper\.jar$/.test(label) || !inScope(topic, label)) continue;
    const [mode, type, hash, size] = header.split(/\s+/);
    let sha256 = "";
    if (/^100/.test(mode) && type === "blob" && Number(size) <= 1024 * 1024) {
      const { stdout } = await execute("/usr/bin/git", ["--no-lazy-fetch", "cat-file", "blob", hash],
        { cwd: project, encoding: "buffer", timeout: 15000 });
      sha256 = createHash("sha256").update(stdout).digest("hex");
    }
    artifacts.push({ label, sha256, verified: wrapperDigests.includes(sha256) });
  }
  return artifacts;
}

// T3 0.1.17 stores timing fields in the turn item. Only aggregate counters leave
// SQLite. Bound the read by project, age and run count, off the server event loop.
async function history(project: string) {
  const path = Buffer.from(project).toString("hex");
  const query = `
    WITH eligible AS MATERIALIZED (
      SELECT r.run_id, CASE WHEN r.completed_at >= strftime('%Y-%m-%dT%H:%M:%SZ','now','-30 days')
        THEN 'last 30 days' ELSE '31 to 190 days ago' END period,
        row_number() OVER (ORDER BY r.completed_at DESC, r.run_id) - 1 AS n,
        count(*) OVER () AS total
      FROM orchestration_v2_projection_runs r
      JOIN orchestration_v2_projection_threads t USING(thread_id)
      JOIN projection_projects p USING(project_id)
      WHERE p.workspace_root = CAST(X'${path}' AS TEXT)
        AND p.deleted_at IS NULL AND t.deleted_at IS NULL
        AND r.completed_at >= strftime('%Y-%m-%dT%H:%M:%SZ','now','-190 days')
    ), recent AS MATERIALIZED (
      SELECT run_id, period
      FROM eligible WHERE n = 0 OR n * 1000 / total > (n - 1) * 1000 / total
    ), calls AS MATERIALIZED (
      SELECT period, run_id, thread_id, status,
        CASE WHEN type = 'command_execution' THEN 'shell'
          WHEN json_extract(payload_json,'$.toolName') LIKE '%pull_request%' THEN 'pull requests'
          WHEN json_extract(payload_json,'$.toolName') LIKE '%delegate_task%' THEN 'delegation'
          WHEN json_extract(payload_json,'$.toolName') LIKE '%preview_%' THEN 'browser'
          WHEN json_extract(payload_json,'$.toolName') LIKE '%device_%' THEN 'device'
          ELSE 'other tools' END category,
        round((julianday(json_extract(payload_json,'$.completedAt')) -
               julianday(json_extract(payload_json,'$.startedAt'))) * 86400, 2) seconds
      FROM recent JOIN orchestration_v2_projection_turn_items USING(run_id)
      WHERE type IN ('command_execution','dynamic_tool')
        AND status IN ('completed','failed')
    ), ranked AS (
      SELECT *, row_number() OVER (PARTITION BY period, category ORDER BY seconds NULLS LAST) position,
        count(seconds) OVER (PARTITION BY period, category) timed FROM calls
    )
    SELECT period, category, (SELECT count(*) FROM eligible WHERE period = ranked.period) eligibleRuns,
      (SELECT count(*) FROM recent WHERE period = ranked.period) sampleRuns, count(*) calls,
      sum(status='failed') failures, count(DISTINCT CASE WHEN status='failed' THEN run_id END) affectedRuns,
      count(DISTINCT CASE WHEN status='failed' THEN thread_id END) affectedThreads,
      timed, round(sum(seconds), 1) cumulativeSeconds,
      max(CASE WHEN position = (timed + 1) / 2 THEN seconds END) p50Seconds,
      max(CASE WHEN position = (timed * 95 + 99) / 100 THEN seconds END) p95Seconds
    FROM ranked GROUP BY period, category`;
  const { stdout } = await execute("/usr/bin/sqlite3", ["-readonly", "-init", "/dev/null", "-json",
    database, query], { timeout: 60000 });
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

function inScope(topic: Topic, label: string) {
  if (topic === "test-quality")
    return /(^|[/.\-_])(tests?|specs?|__tests__|e2e|integration|vitest|playwright)([/.\-_]|$)|(?:Tests?|Spec)\./i.test(label);
  if (topic === "ci-performance")
    return /(^|\/)(\.github\/workflows|\.github\/actions|\.circleci|\.gitlab-ci|ci|dagger|Jenkinsfile)([/.\-_]|$)/i.test(label);
  return topic === "repository-audit";
}

function plan(topic: Topic, files: Item[], backlog: Item[]) {
  const focus = (...areas: string[]) => areas.map(label => [{ label }]);
  switch (topic) {
    case "repository-audit": return batches(files);
    case "test-quality": return batches(files.filter(f => inScope(topic, f.label)));
    case "ci-performance": return [...focus("30-day CI run history"), ...batches(files.filter(f => inScope(topic, f.label)))];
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

// Budget the complete serialized request, including instructions and JSON
// escaping. Leave room below the server's 120,000 character input limit.
const messageBudget = 90000;
function requests<T>(items: T[], brief: (batch: T[]) => string) {
  const result: T[][] = [];
  for (const item of items) {
    const batch = result.at(-1);
    if (batch && batch.length < 40 && brief([...batch, item]).length <= messageBudget) batch.push(item);
    else result.push([item]);
  }
  return result;
}

const assess = Effect.fn(function* (topic: Topic, batch: Item[], n: number, context: any) {
  const { project, commit, metrics, journal } = context;
  const options = { project, runtimeMode: "full-access", interactionMode: "plan", timeout: "1 hour" };
  const brief = (task: string, data: unknown[]) => [rules, task,
    JSON.stringify({ topic, commit, metrics, items: indexed(data) })].join("\n");
  const reader = yield* investigate(`${topic}-read-${n}`, {
    ...options, brief: brief(tasks[topic], batch), returns: investigation,
  }, journal);
  const missing = (reason: string) => batch.map(({ label }) => ({ label, reason }));
  if (reader.outcome === "failed")
    return { baseline: "", checked: 0, gaps: missing(reader.reason), reviewed: [] };
  const { value } = reader;
  const { baseline } = value;
  const valid = complete([...value.checked, ...value.gaps.map(g => g.index)], batch.length);
  const gaps = valid
    ? value.gaps.map(g => ({ label: batch[g.index].label, reason: g.reason }))
    : missing(`Invalid coverage in batch ${n}`);
  const candidates = value.findings.map(({ index, finding }) => ({
    topic, item: valid && value.checked.includes(index) ? batch[index] : null, finding,
  }));
  const checked = batch.length - gaps.length;
  if (valid && candidates.some(row => !row.item))
    gaps.push({ label: `${topic} batch ${n}`, reason: "Finding has no checked source" });
  const reviewed = [];
  const parts = requests(candidates, rows => brief(review, rows));
  for (const [part, rows] of parts.entries()) {
    const message = brief(review, rows);
    const check = message.length > messageBudget
      ? { outcome: "failed", reason: "Review item exceeds the message budget" }
      : yield* investigate(`${topic}-review-${n}-${part}`, {
          ...options, brief: message, returns: verdicts,
        }, journal, true);
    if (check.outcome === "failed" || !complete(check.value.verdicts.map(v => v.index), rows.length)) {
      const reason = check.outcome === "failed" ? check.reason : `Invalid verdicts in batch ${n}/${part}`;
      gaps.push({ label: `${topic} review ${n}/${part}`, reason });
      reviewed.push(...rows.map(row => ({ ...row, status: "uncertain", evidence: reason })));
      continue;
    }
    for (const { index, status, evidence } of check.value.verdicts) reviewed.push({
      ...rows[index], status: rows[index].item ? status : "uncertain",
      evidence: rows[index].item ? evidence : `Unverified source coverage. ${evidence}`,
    });
  }
  return { baseline, checked, gaps, reviewed };
});

const summarize = Effect.fn(function* (project: string, commit: string, records: any[], prior: any[] = [], agentModel = model) {
  const brief = (rows: any[]) => [rules, group,
    JSON.stringify({ commit, items: indexed(rows) })].join("\n");
  const parts = requests(records, brief);
  const findings = [...prior];
  const ungrouped = [];
  for (const [part, rows] of parts.entries()) {
    const message = brief(rows);
    if (message.length > messageBudget) {
      ungrouped.push(...rows);
      continue;
    }
    // Use a durable agent, not agent.try. Resume retries only the failed
    // batch. A local index must name exactly one record from this batch.
    const returns = groups.check(Schema.makeFilter(({ groups }) =>
      (groups.every(g => g.sources.length > 0) && complete(groups.flatMap(g => g.sources), rows.length)) ||
      `Use every index 0 through ${rows.length - 1} exactly once across nonempty source lists.`));
    const { value } = yield* T3.within("repository-agents", agentPool,
      T3.agent(`deduplicate-${part}`, {
        project, runtimeMode: "full-access", interactionMode: "plan", timeout: "1 hour",
        model: agentModel, brief: message, returns,
      }));
    for (const g of value.groups)
      findings.push({ ...g, sources: g.sources.map(i => rows[i]) });
  }
  const rank = { high: 3, medium: 2, low: 1 };
  findings.sort((a, b) => rank[b.impact] - rank[a.impact] || rank[a.risk] - rank[b.risk]);
  return { findings, groupingBatches: parts.length - ungrouped.length,
    ...(ungrouped.length ? { ungrouped, groupingError: "Individual sources exceeded the grouping budget" } : {}) };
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
  // Older private templates also choose a reviewer and a quota fallback.
  const brief = [ship, JSON.stringify({ commit, runId, finding }), JSON.stringify({
    overrideEarlierModelInstructions: {
      roles: ["work", "independent review"],
      target: { providerInstanceId: model.instanceId, model: modelName, options: modelOptions },
      allowFallback: false,
    },
  })];
  const result = yield* T3.within("repository-agents", agentPool, T3.agent.try("ship-codex", {
    project, model, runtimeMode: "full-access", interactionMode: "default",
    workspace: { type: "worktree", baseRef: base.value, startFromOrigin: true },
    quiet: "1 hour", timeout: "4 hours",
    brief: brief.join("\n"),
    returns: Schema.Struct({ status: Schema.Literals(["merged", "blocked"]), evidence: Schema.String }),
  }));
  return result.outcome === "done" ? result.value : { status: "blocked", evidence: result.reason };
});

type Workflow = Topic | "repository-health";
const validRepo = /^[\w-][\w.-]*$/;
const restoreReport = Effect.fn(function* (workflow: Workflow | "repository-recovery", repo: string, recoverRun: string) {
  if (!validRepo.test(repo) || !/^[a-f0-9]{32}$/.test(recoverRun))
    return yield* T3.stop("Use a checkout name and original run ID.");
  const saved = yield* T3.step("recover", { returns: Schema.String },
    Effect.tryPromise(() => recover(workflow, repo, recoverRun)));
  const { ungrouped, findings, ...inventory } = JSON.parse(saved);
  const { commit, sections } = inventory;
  const label = `${workflow} · recovered · ${repo} @ ${commit.slice(0, 10)}`;
  yield* T3.title(label);
  const summary = yield* summarize(join(root, repo), commit, ungrouped, findings);
  const incomplete = !!summary.groupingError || sections.some(s => s.gaps.length > 0);
  if (incomplete) yield* T3.title(`Incomplete · ${label}`);
  return { repo, ...inventory, recoverRun, incomplete, ...summary };
});

// Recovery has its own run queue but shares the agent pool with investigations.
T3.workflow("repository-recovery", {
  version: 1, concurrency: runsPerWorkflow, resumeAfter: [],
  payload: Schema.Struct({
    repo: Schema.String, recoverRun: Schema.String,
    workflow: Schema.Literals([...topics, "repository-health", "repository-recovery"] as const),
  }),
}, Effect.fn(function* ({ repo, workflow, recoverRun }) {
  return yield* restoreReport(workflow, repo, recoverRun);
}));

const target = {
  repo: Schema.String, revision: Schema.optional(Schema.String),
  since: Schema.optional(Schema.String), full: Schema.optional(Schema.Boolean),
};

function register(name: Workflow | "repository-inventory", version: number, journal: Journal, latest = false, opusOption = false) {
  const preview = name === "repository-inventory";
  T3.workflow(name, {
    version, concurrency: runsPerWorkflow, resumeAfter: [],
    payload: preview ? Schema.Struct({
      ...target, workflow: Schema.Literals([...topics, "repository-health"] as const),
    }) : Schema.Struct({
      ...target, mode: Schema.optional(Schema.Literals(["inventory", "audit", "ship"])),
      recoverRun: Schema.optional(Schema.String),
      ...(opusOption ? { opus: Schema.optional(Schema.Boolean) } : {}),
    }),
  }, Effect.fn(function* (input, run) {
    const { repo, revision, since, recoverRun, full, opus } = input;
    const workflow: Workflow = preview ? input.workflow : name;
    const mode = preview ? "inventory" : input.mode ?? "audit";
    if (!validRepo.test(repo)) return yield* T3.stop("Use a checkout name.");
    const project = join(root, repo);
    if (recoverRun !== undefined) {
      if (latest) return yield* T3.stop("Start repository-recovery with repo, workflow and recoverRun.");
      if (mode !== "audit" || revision !== undefined || since !== undefined)
        return yield* T3.stop("Recovery requires only the checkout and original run ID.");
      return yield* restoreReport(workflow, repo, recoverRun);
    }
    if (opus && mode === "ship") return yield* T3.stop("Opus runs are read-only. Ship without opus.");
    if ([revision, since].some(value => value !== undefined && !fullCommit.test(value)))
      return yield* T3.stop("Use full commit IDs.");
    const selected: readonly Topic[] = workflow === "repository-health" ? topics : [workflow];
    const tracked = fileTopics.filter(topic => selected.includes(topic));
    if (since && (mode === "ship" || full || !tracked.length || workflow === "repository-health"))
      return yield* T3.stop("Use a read-only file audit for changes since a commit.");
    const snapshotData = yield* T3.step("inventory", {
      returns: Schema.Struct({ commit: Schema.String, files: strings, changes: strings, now: Schema.Number,
        scopes: Schema.optional(Schema.Array(Schema.Struct({
          topic: Schema.String, since: Schema.String, changes: strings,
        }))),
      }),
    }, Effect.tryPromise(() => snapshot(project, revision, since, latest ? tracked : [], full || mode === "ship")));
    const { commit, files, now, changes, scopes = [] } = snapshotData;
    const scopeFor = (topic: Topic) => since ? { since, changes } : scopes.find(s => s.topic === topic);
    const scope = workflow === "repository-health" ? undefined : scopeFor(workflow);
    const suffix = scope ? ` since ${scope.since.slice(0, 10)}` : scopes.length ? " · incremental" : "";
    const label = `${workflow} · ${mode} · ${repo} @ ${commit.slice(0, 10)}${suffix}`;
    yield* T3.title(label);
    const entries = files.map(file => {
      const tab = file.indexOf("\t");
      return { label: file.slice(tab + 1), bytes: Number(file.slice(0, tab).trim().split(/\s+/)[3]) || 0 };
    });
    // Earlier complete reports did not verify wrapper provenance. Check all
    // wrappers at this revision even when their paths are outside the delta.
    const artifactTopic = workflow === "repository-health" ? "repository-audit" : workflow;
    const artifacts = latest && (tracked.length || workflow === "ci-performance")
      ? yield* T3.step("wrapper-provenance", {
          returns: Schema.Array(Schema.Struct({ label: Schema.String, sha256: Schema.String, verified: Schema.Boolean })),
        }, Effect.tryPromise(() => wrappers(project, files, artifactTopic)))
      : [];
    const binary = new Set(artifacts.map(a => a.label));
    const workFor = (topic: Topic, backlog: Item[]) => {
      const range = scopeFor(topic);
      const included = range && new Set(range.changes);
      const inputs = entries.filter(e => (!included || included.has(e.label)) && !binary.has(e.label));
      return plan(topic, inputs, backlog);
    };
    const inventory = { repo, commit, files: files.length,
      ...(scope ? { since: scope.since, changes: scope.changes } : {}),
      ...(preview ? { workflow } : {}),
      ...(artifacts.length ? { artifacts } : {}) };
    if (mode === "inventory") {
      const planned = selected.map(topic => ({ topic, ...(workflow === "repository-health" ? scopeFor(topic) : {}),
        batches: topic === "backlog-triage" ? null : workFor(topic, []).length }));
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
      const range = scopeFor(topic);
      const work = workFor(topic, backlog);
      if (topic === artifactTopic) {
        for (const artifact of artifacts) {
          if (!artifact.verified) gaps.push({ label: artifact.label, reason: "Unverified Gradle wrapper" });
        }
      }
      if (!work.length && !range && topic !== "backlog-triage" && !artifacts.some(a => inScope(topic, a.label)))
        gaps.push({ label: topic, reason: "No matching files" });
      // Queue steps are numbered by acquisition order. Reserve one per batch
      // so review and fallback timing cannot reorder them on replay. Keep
      // v4 at its original width because it reserved a place per attempt.
      const results = yield* Effect.all(work.map((batch, n) => {
        const task = assess(topic, batch, n, { project, commit, journal: opus ? "opus" : journal,
          metrics: usesHistory ? metrics : undefined });
        return journal === "v4" ? task : T3.within("repository-agents", agentPool, task);
      }), { concurrency: journal === "v4" ? 2 : 4 });
      const reviewed = results.flatMap(r => r.reviewed);
      const missing = results.flatMap(r => r.gaps);
      const items = work.reduce((sum, batch) => sum + batch.length, 0);
      sections.push({ topic, items, ...(range ? { since: range.since } : {}),
        checked: results.reduce((sum, r) => sum + r.checked, 0),
        gaps: [...gaps, ...missing],
        baselines: results.map(r => r.baseline).filter(Boolean), recent,
        uncertain: reviewed.filter(v => v.status === "uncertain"),
        rejected: reviewed.filter(v => v.status === "rejected").length,
        rejectedReasons: reviewed.filter(v => v.status === "rejected") });
      confirmed.push(...reviewed.filter(v => v.status === "confirmed"));
    }
    const summary = yield* summarize(project, commit, confirmed, [], opus ? opusModel : model);
    const incomplete = !!summary.groupingError || sections.some(s => s.gaps.length > 0);
    if (incomplete) yield* T3.title(`Incomplete · ${label}`);
    const report = { ...inventory, sections, incomplete, ...summary };
    if (incomplete || mode !== "ship" || !summary.findings?.length) return report;
    return { ...report, action: yield* act(project, commit, run.id, summary.findings) };
  }));
}

// Preview without waiting behind the audit whose scope is being checked.
register("repository-inventory", 1, "current", true);
register("repository-health", 4, "v4");
register("test-quality", 4, "v4");
for (const workflow of [...topics, "repository-health"] as const) {
  const legacyVersion = workflow === "repository-audit" ? 6 : 5;
  register(workflow, legacyVersion, "legacy-review");
  register(workflow, legacyVersion + 1, "current");
  register(workflow, legacyVersion + 2, "current");
  register(workflow, legacyVersion + 3, "current", true);
  register(workflow, legacyVersion + 4, "current", true);
  register(workflow, legacyVersion + 5, "current", true, true);
}
