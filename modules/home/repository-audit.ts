import { execFileSync } from "node:child_process";
import { realpathSync } from "node:fs";
import { dirname, join } from "node:path";

const { root, rules, read, review, group } = @config@;
const strings = Schema.Array(Schema.String);
const indices = Schema.Array(Schema.Number);
const gap = Schema.Struct({ index: Schema.Number, reason: Schema.String });
const verdict = Schema.Struct({
  index: Schema.Number,
  status: Schema.Literals(["confirmed", "rejected", "uncertain"]),
  evidence: Schema.String,
});
const opus = { instanceId: "claudeAgent", model: "claude-opus-5-6",
  options: [{ id: "effort", value: "xhigh" }] };
const neon = { instanceId: "antigravity", model: "gemini-4-neon",
  options: [{ id: "thought_level", value: "high" }] };
const astra = (value: string) => ({ instanceId: "codex", model: "gpt-6.3-astra",
  options: [{ id: "reasoningEffort", value }] });

const runAgent = Effect.fn(function* (name: string, options: any) {
  const models = options.model === neon ? [neon, astra("high"), opus] : [opus, astra("xhigh"), neon];
  for (const model of models) {
    const result = yield* T3.agent.try(`${name}-${model.instanceId}`, { ...options, model });
    if (result.outcome === "done") return result;
    if (model === models.at(-1) || !/quota|usage limit|rate limit|out of credits/i.test(result.reason))
      return result;
  }
});

function complete(ids: number[], count: number) {
  return ids.length === count && new Set(ids).size === count &&
    ids.every(i => Number.isInteger(i) && i >= 0 && i < count);
}

T3.workflow("repository-audit", {
  version: 1, concurrency: 1, resumeAfter: [],
  payload: Schema.Struct({ repo: Schema.String, mode: Schema.Literals(["inventory", "audit"]) }),
}, Effect.fn(function* ({ repo, mode }) {
  if (!/^[\w.-]+$/.test(repo) || repo.startsWith("."))
    return yield* T3.stop("Use a checkout name.");
  const project = join(root, repo);
  const { commit, files } = yield* T3.step("inventory", {
    returns: Schema.Struct({ commit: Schema.String, files: strings }),
  }, Effect.try(() => {
    const git = (...args: string[]) => execFileSync("/usr/bin/git", ["--no-lazy-fetch", ...args],
      { cwd: project, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
    if (dirname(realpathSync(project)) !== realpathSync(root) ||
        realpathSync(git("rev-parse", "--show-toplevel").trim()) !== realpathSync(project))
      throw new Error("Expected a repository directly under the checkout directory.");
    const commit = git("rev-parse", "--verify", "HEAD^{commit}").trim();
    const files = git("ls-tree", "-rzl", commit).split("\0").slice(0, -1);
    return { commit, files };
  }));
  yield* T3.title(`${mode} · ${repo} @ ${commit.slice(0, 10)}`);
  const batches: string[][] = [];
  let bytes = 0;
  for (const file of files) {
    const size = Number(file.split("\t", 1)[0].trim().split(/\s+/)[3]) || 0;
    if (!batches.length || bytes + size > 180000 || batches.at(-1)!.length >= 50) {
      batches.push([]);
      bytes = 0;
    }
    batches.at(-1)!.push(file.slice(file.indexOf("\t") + 1));
    bytes += size;
  }
  const inventory = { repo, commit, files: files.length, batches: batches.length };
  if (mode === "inventory") return inventory;

  const options = { project, runtimeMode: "full-access", interactionMode: "plan", timeout: "1 hour" };
  const brief = (task: string, data: unknown[]) =>
    [rules, commit, task, JSON.stringify(data.map((value, index) => ({ index, value })))].join("\n");

  const results = yield* Effect.all(batches.map((paths, n) => Effect.gen(function* () {
    const reader = yield* runAgent(`read-${n}`, {
      ...options, model: opus, brief: brief(read, paths),
      returns: Schema.Struct({ checked: indices, gaps: Schema.Array(gap), findings: strings }),
    });
    const missing = (reason: string) => ({ gaps: paths.map(path => ({ path, reason })), reviewed: [] });
    if (reader.outcome === "failed") return missing(reader.reason);
    const { value } = reader;
    if (!complete([...value.checked, ...value.gaps.map(g => g.index)], paths.length))
      return missing(`Invalid coverage in batch ${n}`);
    const gaps = value.gaps.map(g => ({ path: paths[g.index], reason: g.reason }));
    if (!value.findings.length) return { gaps, reviewed: [] };
    const check = yield* runAgent(`review-${n}`, {
      ...options, model: neon, brief: brief(review, value.findings),
      returns: Schema.Struct({ verdicts: Schema.Array(verdict) }),
    });
    if (check.outcome === "failed" || !complete(check.value.verdicts.map(v => v.index), value.findings.length))
      return { gaps, reviewed: value.findings.map(finding => ({ finding, status: "uncertain",
        evidence: check.outcome === "failed" ? check.reason : `Invalid verdicts in batch ${n}` })) };
    return { gaps, reviewed: check.value.verdicts.map(v => ({ ...v, finding: value.findings[v.index] })) };
  })), { concurrency: 2 });

  const gaps = results.flatMap(r => r.gaps);
  const reviewed = results.flatMap(r => r.reviewed);
  const confirmed = reviewed.filter(v => v.status === "confirmed");
  const report = { ...inventory, checked: files.length - gaps.length, gaps,
    uncertain: reviewed.filter(v => v.status === "uncertain"),
    rejected: reviewed.filter(v => v.status === "rejected").length };
  if (!confirmed.length) return { ...report, findings: [] };
  const grouped = yield* runAgent("deduplicate", {
    ...options, model: opus, brief: brief(group, confirmed.map(({ finding, evidence }) => ({ finding, evidence }))),
    returns: Schema.Struct({ groups: Schema.Array(Schema.Struct({ sources: indices, summary: Schema.String })) }),
  });
  if (grouped.outcome === "failed") return { ...report, groupingError: grouped.reason, ungrouped: confirmed };
  const { groups } = grouped.value;
  if (groups.some(v => !v.sources.length) || !complete(groups.flatMap(v => v.sources), confirmed.length))
    return { ...report, groupingError: "Invalid source mapping", ungrouped: confirmed };
  return { ...report, findings: groups.map(g => ({
    summary: g.summary, sources: g.sources.map(i => confirmed[i]),
  })) };
}));
