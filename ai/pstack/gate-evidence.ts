// T3 Code 0.1.16 injects these globals. No triggers, agent calls or forge access.
import { execFile } from "node:child_process";

const { workflow, runs, step, wait, store, stop, tags } = T3;
const name = "gate-evidence";
const payload = Schema.Struct({
  objective: Schema.String,
  revision: Schema.String,
  holds: Schema.Array(Schema.String),
  regime: Schema.String,
  scope: Schema.Array(Schema.String),
  window: Schema.Array(Schema.Number),
});
const verdict = Schema.Struct({
  blocker: Schema.NullOr(Schema.String),
  n: Schema.optional(Schema.Number),
  p50Ms: Schema.optional(Schema.Number),
  p95Ms: Schema.optional(Schema.Number),
});

const blocked = Effect.fn(function* (reason: string) {
  yield* tags(["blocked"]);
  return yield* stop(reason);
});

workflow(name, { version: 1, payload, resumeAfter: [] }, Effect.fn(function* (goal, run) {
  if (goal.holds.length) return yield* blocked("original hold");
  const key = `${goal.objective}/${goal.revision}`;
  if (!/^[a-z0-9][a-z0-9-]{0,63}$/.test(goal.objective) || !/^[0-9a-f]{40}$/.test(goal.revision)
      || !goal.regime.trim() || goal.window.length !== 2) {
    return yield* blocked("invalid objective, revision, regime or window");
  }
  // Only T3's own idempotency key can elect the owner. Arbitrary CLI keys fail closed.
  const owner = yield* step.try("owner", { returns: Schema.Boolean }, Effect.gen(function* () {
    const matches = yield* runs({ workflow: name, keyPrefix: key });
    return matches.some(row => row.key === key && row.id === run.id);
  }));
  if (owner.outcome !== "done" || !owner.value) return yield* blocked("wrong run key");

  for (const stage of ["turn", "pr"]) {
    // A wake conveys no proof. Re-read the independent observer's current record
    // inside a new journalled step, even if the last checkpoint met both budgets.
    const wake = yield* wait(stage, { returns: Schema.Null, timeout: "24 hours" });
    if (Option.isNone(wake)) return yield* blocked(`${stage} timed out`);
    const check = yield* step.try(`verify-${stage}`, { returns: verdict }, Effect.gen(function* () {
      const record = yield* store.entry(`gate-proof/${goal.objective}`, Schema.Json).get;
      const proof = Option.getOrNull(record);
      // Use a fixed store path and stdin. Keep T3's event loop free.
      const output = yield* Effect.tryPromise(() => new Promise<string>((resolve, reject) => {
        const child = execFile("@verifier@", [], { timeout: 5000 }, (error, stdout) =>
          error ? reject(error) : resolve(stdout));
        child.stdin.on("error", reject);
        child.stdin.end(JSON.stringify({ goal, run: run.id, stage, proof }));
      }));
      return yield* Effect.try(() => JSON.parse(output));
    }));
    if (check.outcome !== "done") return yield* blocked(`${stage} verifier failed`);
    if (check.value.blocker !== null) return yield* blocked(`${stage}: ${check.value.blocker}`);
    if (stage === "pr") {
      yield* tags(["achieved"]);
      return { outcome: "achieved", key, ...check.value };
    }
  }
}));
