// Native T3 step. Only the UTC window comes from the caller. Never journal
// API responses, process errors or credentials, even on a failed read.
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";

const { workflow, runs, step, stop } = T3;
const name = "gate-history";
const repo = Number("@repositoryId@");
const gate = ".github/workflows/gate.yml";
const digest = (s: string) => createHash("sha256").update(s.toLowerCase()).digest("hex");
const payload = Schema.Struct({ start: Schema.String, end: Schema.String });
class Incomplete extends Error {}

function utc(s: unknown): number {
  if (typeof s !== "string" || !/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/.test(s)
      || !Number.isFinite(Date.parse(s)) || new Date(s).toISOString() !== s.replace("Z", ".000Z")) {
    throw new Incomplete("invalid UTC timestamp");
  }
  return Date.parse(s);
}

type RecordValue = Record<string, unknown>;
function record(value: unknown): value is RecordValue {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

// execFile rejects with stdout, stderr and the command. Discard that error
// at the boundary. Only the verifier receives input, always over stdin.
async function read(file: string, args: string[], timeout: number, input?: string) {
  const stdout = await new Promise<string>((resolve, reject) => {
    const fail = () => reject(new Incomplete(input === undefined ? "GitHub read unavailable" : "verifier unavailable"));
    const child = execFile(file, args, { timeout, maxBuffer: 8 * 1024 * 1024 },
      (error, data) => error ? fail() : resolve(data));
    child.stdin.on("error", fail);
    child.stdin.end(input);
  });
  const value: unknown = JSON.parse(stdout, (key, v: unknown) =>
    v !== null && ["created_at", "updated_at", "started_at", "completed_at"].includes(key) ? utc(v) : v);
  if (!record(value)) throw new Incomplete("invalid response");
  return value;
}

async function observe(start: string, end: string) {
  const from = utc(start), until = utc(end), now = Date.now();
  if (from >= until || until > now || until - from > 86400000) {
    throw new Incomplete("use a past UTC window of at most 24 hours");
  }
  if (process.env.GH_TOKEN || process.env.GITHUB_TOKEN || process.env.GH_HOST || process.env.GH_CONFIG_DIR) {
    throw new Incomplete("use the existing default GitHub CLI account");
  }
  const get = (path: string) => {
    const remaining = now + 240000 - Date.now();
    if (remaining <= 0) throw new Incomplete("read deadline reached");
    return read("@gh@", ["api", "--hostname", "github.com", "--method", "GET", path], Math.min(15000, remaining));
  };
  const { login } = await get("user");
  if (typeof login !== "string" || digest(login) !== "@owner@") {
    throw new Incomplete("unexpected GitHub account");
  }
  const base = `repositories/${repo}`;
  const target = await get(base);
  if (!record(target.owner) || target.owner.login !== login
      || target.id !== repo || typeof target.full_name !== "string" || digest(target.full_name) !== "@target@") {
    throw new Incomplete("account or repository mismatch");
  }

  async function pages(path: string, key: "workflow_runs" | "jobs") {
    const all = new Map<number, RecordValue>();
    let total: unknown;
    for (let i = 1; ; i++) {
      const page = await get(`${path}${path.includes("?") ? "&" : "?"}per_page=100&page=${i}`);
      const items = page[key];
      total ??= page.total_count;
      // Reject oversized windows well before the 1,000-run search cap.
      if (!Array.isArray(items) || total !== page.total_count || typeof total !== "number"
          || !Number.isSafeInteger(total) || total < 0 || total > 200
          || items.length !== Math.min(100, total - all.size)) {
        throw new Incomplete("incomplete or oversized listing, split the window");
      }
      for (const item of items) {
        if (!record(item) || typeof item.id !== "number" || !Number.isSafeInteger(item.id) || item.id <= 0 || all.has(item.id)) {
          throw new Incomplete("duplicate or invalid id");
        }
        all.set(item.id, item);
      }
      if (all.size === total) return all;
    }
  }

  const actions = `${base}/actions`;
  const listed = await pages(`${actions}/workflows/gate.yml/runs?event=pull_request&created=${start}..${end}`, "workflow_runs");
  const rows = [];
  for (const [id, listing] of listed) {
    if (listing.created_at === until) continue;
    const first = `${actions}/runs/${id}/attempts/1`;
    const attempt = await get(first);
    for (const run of [listing, attempt]) {
      if (!record(run.repository) || run.repository.id !== repo || run.workflow_id !== Number("@workflowId@")
          || run.event !== "pull_request" || run.path !== gate) throw new Incomplete("unexpected gate");
    }
    const head = listing.head_sha;
    if (typeof head !== "string" || !/^[a-f0-9]{40}$/.test(head) || head !== attempt.head_sha) {
      throw new Incomplete("head mismatch");
    }
    // Pin the matrix at the PR head. This cannot attest a synthetic merge.
    const file = await get(`${base}/contents/${gate}?ref=${head}`);
    if (file.path !== gate || file.type !== "file" || file.sha !== "@gateBlob@") {
      throw new Incomplete("unreviewed gate definition");
    }
    const jobs = await pages(`${first}/jobs`, "jobs");
    rows.push({ listing, attempt, jobs: [...jobs.values()] });
  }
  return read("@verifier@", ["--history"], 5000, JSON.stringify({ window: [from, until], rows }));
}

workflow(name, { version: 1, payload, concurrency: 1, resumeAfter: [] }, Effect.fn(function* ({ start, end }, run) {
  const check = yield* step.try("history", { returns: Schema.Json }, Effect.gen(function* () {
    const key = `${start}/${end}`;
    const owners = yield* runs({ workflow: name, keyPrefix: key });
    if (!owners.some(r => r.key === key && r.id === run.id)) {
      return { status: "incomplete", blocker: "expected start/end key" };
    }
    return yield* Effect.promise(() => observe(start, end).catch((error: unknown) => ({
      status: "incomplete", blocker: error instanceof Incomplete ? error.message : "invalid response",
    })));
  }));
  if (check.outcome !== "done") return yield* stop("incomplete history");
  return { start, end, observation: check.value };
}));
