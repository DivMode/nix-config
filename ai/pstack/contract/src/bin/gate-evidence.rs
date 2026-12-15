//! Pure verifier for one independent, normalized Actions snapshot. T3 owns all state.
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io;

type Check<T> = Result<T, &'static str>;
const REQUIRED: [&str; 8] = [
    "plan",
    "static",
    "browser",
    "api",
    "workers",
    "workers-api-parallel",
    "unit",
    "cutover-ordering",
];

fn number(value: &Value) -> Check<u64> {
    value
        .as_u64()
        .filter(|n| (1..=9_007_199_254_740_991).contains(n))
        .ok_or("invalid id or timestamp")
}

fn sample(row: &Value, goal: &Value, scope: &BTreeSet<&str>) -> Check<u64> {
    let id = number(&row["id"])?;
    if row["regime"] != goal["regime"]
        || row["event"] != "pull_request"
        || row["path"] != ".github/workflows/gate.yml"
        || row["attempt"] != 1
        || row["status"] != "completed"
        || !matches!(row["conclusion"].as_str(), Some("success" | "failure"))
        || !row["head"]
            .as_str()
            .is_some_and(|s| s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err("not a comparable completed first attempt");
    }
    let jobs = row["jobs"].as_array().ok_or("missing jobs")?;
    if row["jobCount"].as_u64() != Some(jobs.len() as u64) {
        return Err("incomplete job list");
    }
    let start = number(&row["createdMs"])?;
    let window = &goal["window"];
    if !(number(&window[0])?..number(&window[1])?).contains(&start) {
        return Err("run outside observation window");
    }
    let mut last = start;
    let mut names = BTreeSet::new();
    for job in jobs {
        if number(&job["runId"])? != id || job["attempt"] != 1 || job["head"] != row["head"] {
            return Err("job belongs to a different run, head or attempt");
        }
        let name = job["name"].as_str().ok_or("missing job name")?;
        if job["conclusion"] == "skipped" {
            continue;
        }
        if !matches!(job["conclusion"].as_str(), Some("success" | "failure"))
            || name.is_empty()
            || !names.insert(name)
        {
            return Err("ambiguous or unfinished job");
        }
        let end = number(&job["completedMs"])?;
        if end < start {
            return Err("job predates run");
        }
        last = last.max(end);
    }
    if &names != scope || last == start {
        return Err("partial or different execution scope");
    }
    // Use the attempt-one record. The listing moves on rerun, and the last
    // executed job can finish before the run publishes its first result.
    let result = number(&row["updatedMs"])?;
    if result < last {
        return Err("first result predates job completion");
    }
    Ok(result - start)
}

fn verify(input: &Value) -> Check<Value> {
    let goal = &input["goal"];
    let proof = &input["proof"];
    if !proof.is_object() {
        return Err("missing independent evidence");
    }
    if proof["holds"] != json!([]) {
        return Err("hold or unknown authorization");
    }
    if proof["run"] != input["run"]
        || proof["stage"] != input["stage"]
        || proof["objective"] != goal["objective"]
        || proof["head"] != goal["revision"]
    {
        return Err("stale run, stage, objective or head");
    }
    let rows = proof["runs"].as_array().ok_or("missing runs")?;
    if proof["source"] != "actions"
        || proof["verified"] != true
        || proof["representative"] != true
        || proof["population"] != rows.len()
        || proof["window"] != goal["window"]
    {
        return Err("unverified, truncated or unrepresentative cohort");
    }
    if rows.len() < 40 {
        return Err("fewer than 40 comparable runs");
    }
    let requested = goal["scope"].as_array().ok_or("missing scope")?;
    let scope: BTreeSet<_> = requested.iter().filter_map(Value::as_str).collect();
    if scope.len() != requested.len() || !REQUIRED.iter().all(|name| scope.contains(name)) {
        return Err("partial or ambiguous requested scope");
    }
    let mut ids = BTreeSet::new();
    let mut times = Vec::with_capacity(rows.len());
    for row in rows {
        if !ids.insert(number(&row["id"])?) {
            return Err("duplicate run");
        }
        times.push(sample(row, goal, &scope)?);
    }
    times.sort_unstable();
    let p50 = times[times.len().div_ceil(2) - 1];
    let p95 = times[(95 * times.len()).div_ceil(100) - 1];
    Ok(json!({"n": times.len(), "p50Ms": p50, "p95Ms": p95,
        "blocker": if p50 < 120_000 && p95 < 180_000 { None } else { Some("gate budget missed") }}))
}

fn main() {
    let result = serde_json::from_reader(io::stdin().lock())
        .map_err(|_| "invalid snapshot")
        .and_then(|input| verify(&input));
    println!(
        "{}",
        result.unwrap_or_else(|reason| json!({"blocker":reason}))
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Value {
        let head = "a".repeat(40);
        let mut scope = REQUIRED;
        scope.sort();
        let runs: Vec<_> = (1..=40)
            .map(|id| {
                let jobs: Vec<_> = scope
                    .iter()
                    .map(|name| {
                        json!({
                            "name":name, "runId":id, "head":head, "attempt":1,
                            "conclusion":"success", "completedMs": 110_000
                        })
                    })
                    .collect();
                json!({"id":id, "head":head, "createdMs":10_000, "conclusion":"success",
                "regime":"current", "event":"pull_request", "path":".github/workflows/gate.yml",
                "attempt":1, "status":"completed", "updatedMs":110_000, "jobCount":jobs.len(), "jobs":jobs})
            })
            .collect();
        json!({"run":"owner", "stage":"pr",
            "goal":{"objective":"latency","revision":head,"regime":"current","scope":scope,"window":[1,200_000]},
            "proof":{"objective":"latency","head":head,"run":"owner","stage":"pr","holds":[],
                "source":"actions","verified":true,"representative":true,"window":[1,200_000],
                "population":40,"runs":runs}})
    }

    #[test]
    fn requested_scope_is_an_unordered_set_of_distinct_jobs() {
        let mut input = snapshot();
        input["goal"]["scope"] = json!(REQUIRED);
        assert_eq!(verify(&input).unwrap()["blocker"], Value::Null);
        input["goal"]["scope"]
            .as_array_mut()
            .unwrap()
            .push(json!("api"));
        assert!(verify(&input).is_err());
    }

    #[test]
    fn nearest_rank_includes_queue_and_failed_first_attempts() {
        let mut input = snapshot();
        for row in &mut input["proof"]["runs"].as_array_mut().unwrap()[..3] {
            row["conclusion"] = json!("failure");
            row["jobs"][0]["conclusion"] = json!("failure");
            row["updatedMs"] = json!(190_000);
        }
        assert_eq!(
            verify(&input).unwrap(),
            json!({"n":40,"p50Ms":100_000,"p95Ms":180_000,"blocker":"gate budget missed"})
        );
        input["proof"]["runs"][0]["updatedMs"] = json!(189_999);
        assert_eq!(verify(&input).unwrap()["blocker"], Value::Null);
        for row in &mut input["proof"]["runs"].as_array_mut().unwrap()[3..22] {
            row["updatedMs"] = json!(130_000);
        }
        assert_eq!(verify(&input).unwrap()["p50Ms"], 120_000);
        assert_eq!(verify(&input).unwrap()["blocker"], "gate budget missed");
    }

    #[test]
    fn a_success_claim_cannot_replace_current_independent_proof() {
        let mut input = snapshot();
        input["claimed"] = json!("achieved");
        for (key, value) in [
            ("holds", json!(["freeze"])),
            ("stage", json!("turn")),
            ("head", json!("b".repeat(40))),
            ("run", json!("other")),
            ("representative", json!(false)),
            ("population", json!(41)),
            ("verified", json!(false)),
        ] {
            let mut bad = input.clone();
            bad["proof"][key] = value;
            assert!(verify(&bad).is_err(), "{key}");
        }
        input["proof"]["runs"].as_array_mut().unwrap().truncate(1);
        input["proof"]["population"] = json!(1);
        assert!(verify(&input).is_err());
        input["proof"] = Value::Null;
        assert!(verify(&input).is_err());
    }

    #[test]
    fn reject_incomparable_or_ambiguous_rows() {
        let input = snapshot();
        for (key, value) in [
            ("id", json!(2)),
            ("attempt", json!(2)),
            ("status", json!("in_progress")),
            ("updatedMs", json!(109_999)),
            ("regime", json!("old")),
            ("event", json!("push")),
            ("conclusion", json!("cancelled")),
            ("jobCount", json!(9)),
            ("createdMs", json!(0)),
        ] {
            let mut bad = input.clone();
            bad["proof"]["runs"][0][key] = value;
            assert!(verify(&bad).is_err(), "{key}");
        }
        for (key, value) in [
            ("runId", json!(2)),
            ("attempt", json!(2)),
            ("head", json!("b".repeat(40))),
            ("name", json!("browser")),
            ("conclusion", json!("skipped")),
        ] {
            let mut bad = input.clone();
            bad["proof"]["runs"][0]["jobs"][0][key] = value;
            assert!(verify(&bad).is_err(), "{key}");
        }
        let mut late = input;
        late["goal"]["window"] = json!([12_000, 200_000]);
        late["proof"]["window"] = late["goal"]["window"].clone();
        assert!(verify(&late).is_err(), "run predates requested window");
    }
}
