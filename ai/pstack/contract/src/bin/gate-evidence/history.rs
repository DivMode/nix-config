//! Describe first attempts at the window cutoff. The native reader pins the
//! workflow at each head and reconciles pages before sending the raw records.
use super::{missed, nearest_ranks, number, Check, FirstAttempt, MIN_SAMPLE, REQUIRED};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const OPTIONAL: [&str; 4] = ["ios", "android", "rust", "rust-api"];
const MATRIX: &str = "database-lanes (${{ matrix.group }})";

pub(super) fn incomplete(reason: &'static str) -> Value {
    json!({"status":"incomplete", "blocker":reason})
}

fn conclusion(record: &Value) -> Check<Option<&str>> {
    match (record["status"].as_str(), record.get("conclusion")) {
        (Some("completed"), Some(value)) => match value.as_str() {
            Some(s @ ("success" | "failure" | "cancelled" | "skipped")) => Ok(Some(s)),
            _ => Err("unknown conclusion"),
        },
        (
            Some("queued" | "requested" | "pending" | "waiting" | "in_progress"),
            Some(Value::Null),
        ) => Ok(None),
        _ => Err("inconsistent status or conclusion"),
    }
}

fn lane_ran(job: &Value, group: &str) -> Check<bool> {
    let steps = job["steps"].as_array().ok_or("missing database steps")?;
    let expected = format!("Database lane {group}");
    let mut matching = steps.iter().filter(|s| s["name"] == expected);
    let step = matching.next().ok_or("missing database lane step")?;
    if matching.next().is_some() {
        return Err("ambiguous database lane step");
    }
    match conclusion(step)? {
        Some("success" | "failure") => Ok(true),
        Some("skipped" | "cancelled") => Ok(false),
        _ => Err("unfinished database lane step"),
    }
}

struct Execution<'a> {
    scope: BTreeSet<&'a str>,
    last: u64,
    full: bool,
}

fn execution<'a>(
    run: &FirstAttempt,
    jobs: &'a [Value],
    first: Option<&str>,
    ids: &mut BTreeSet<u64>,
) -> Check<Execution<'a>> {
    let (direct, groups) = REQUIRED.split_at(3);
    let mut seen = BTreeSet::new();
    let mut scope = BTreeSet::new();
    let mut interrupted = false;
    let mut last = run.created;
    for job in jobs {
        run.check_job(&job["run_id"], &job["head_sha"], &job["run_attempt"])?;
        let result = conclusion(job)?;
        let raw = job["name"].as_str().ok_or("missing job name")?;
        let name = match raw {
            MATRIX if result == Some("skipped") => MATRIX,
            s if direct.contains(&s) || OPTIONAL.contains(&s) => s,
            _ => raw
                .strip_prefix("database-lanes (")
                .and_then(|s| s.strip_suffix(')'))
                .filter(|s| groups.contains(s))
                .ok_or("unknown gate job")?,
        };
        if !ids.insert(number(&job["id"])?) || !seen.insert(name) {
            return Err("duplicate job id or name");
        }
        match result {
            // A skipped job can have both timestamps with no runner.
            Some("skipped") => continue,
            // A cancelled optional job cannot make this a smaller full scope.
            Some("cancelled") => {
                interrupted = true;
                if job["runner_id"].is_null() {
                    continue;
                }
            }
            None if first.is_none() => continue,
            Some("success" | "failure") => (),
            _ => return Err("unfinished job in completed attempt"),
        }
        number(&job["runner_id"])?;
        let start = number(&job["started_at"])?;
        let end = number(&job["completed_at"])?;
        if start < run.created || end < start {
            return Err("invalid job interval");
        }
        last = last.max(end);
        if result != Some("cancelled") && (!groups.contains(&name) || lane_ran(job, name)?) {
            scope.insert(name);
        }
    }
    // GitHub reports a single skipped job when it never expands the matrix.
    let placeholder = seen.contains(MATRIX);
    if placeholder && groups.iter().any(|name| seen.contains(name)) {
        return Err("inconsistent matrix layout");
    }
    if matches!(first, Some("success" | "failure"))
        && (!direct.iter().all(|name| seen.contains(name))
            || !placeholder && !groups.iter().all(|name| seen.contains(name)))
    {
        return Err("missing gate jobs");
    }
    let full = !interrupted && REQUIRED.iter().all(|name| scope.contains(name));
    if full && last == run.created {
        return Err("missing job wall time");
    }
    Ok(Execution { scope, last, full })
}

#[derive(Default)]
struct Cohort {
    times: Vec<u64>,
    failed_first: usize,
}

impl Cohort {
    fn add(&mut self, duration: u64, failed: bool) {
        self.times.push(duration);
        self.failed_first += usize::from(failed);
    }

    fn stats(mut self) -> Value {
        let n = self.times.len();
        let (p50, p95) = nearest_ranks(&mut self.times).unzip();
        let status = if n < MIN_SAMPLE {
            "incomplete"
        } else if p50.zip(p95).is_some_and(|(p50, p95)| missed(p50, p95)) {
            "unmet"
        } else {
            "needs-review"
        };
        json!({"n":n, "failedFirst":self.failed_first, "p50Ms":p50, "p95Ms":p95,
            "shortfall":MIN_SAMPLE.saturating_sub(n), "status":status})
    }
}

pub(super) fn report(input: &Value) -> Check<Value> {
    let window = &input["window"];
    let cutoff = number(&window[1])?;
    if input.as_object().map(|o| o.len()) != Some(2)
        || window.as_array().map(|a| a.len()) != Some(2)
        || number(&window[0])? >= cutoff
    {
        return Err("expected only a fixed window and raw rows");
    }
    let rows = input["rows"].as_array().ok_or("missing rows")?;
    let mut run_ids = BTreeSet::new();
    let mut job_ids = BTreeSet::new();
    let mut output = Vec::with_capacity(rows.len());
    let mut aggregate = Cohort::default();
    let mut scopes = BTreeMap::<Vec<&str>, Cohort>::new();
    let mut attrition = BTreeMap::from([("partial", 0), ("cancelled", 0), ("unfinished", 0)]);
    let mut finals = BTreeMap::from([
        ("success", 0),
        ("failure", 0),
        ("cancelled", 0),
        ("unfinished", 0),
        ("unknown", 0),
    ]);
    let mut reruns = 0;
    for row in rows {
        let listing = &row["listing"];
        let attempt = &row["attempt"];
        let jobs = row["jobs"].as_array().ok_or("missing jobs")?;
        let run = FirstAttempt::parse(
            attempt,
            &attempt["head_sha"],
            &attempt["created_at"],
            window,
        )?;
        if row.as_object().map(|o| o.len()) != Some(3)
            || !run_ids.insert(run.id)
            || attempt["run_attempt"] != 1
            || ["id", "head_sha", "event", "path", "created_at"]
                .iter()
                .any(|k| listing[k] != attempt[k])
        {
            return Err("duplicate or mismatched first attempt");
        }
        let latest = number(&listing["run_attempt"])?;
        let updated = number(&attempt["updated_at"])?;
        // Even without a rerun, the listing and attempt can differ by a
        // second. Only a later attempt needs a separate final timestamp.
        let final_updated = if latest == 1 {
            updated
        } else {
            number(&listing["updated_at"])?
        };
        let first = conclusion(attempt)?;
        let final_result = conclusion(listing)?;
        if first == Some("skipped")
            || final_result == Some("skipped")
            || updated < run.created
            || final_updated < updated
            || latest == 1 && first != final_result
            || latest > 1 && first.is_none()
        {
            return Err("inconsistent attempt history");
        }
        let Execution { scope, last, full } = execution(&run, jobs, first, &mut job_ids)?;
        let duration = first
            .map(|_| run.duration(&attempt["updated_at"], last))
            .transpose()?;
        let first_at_cutoff = first.filter(|_| updated <= cutoff);
        // The listing only describes the latest attempt. A later rerun
        // can hide a completed result or work still running at cutoff.
        let at_cutoff = if first_at_cutoff.is_none() {
            "unfinished"
        } else if final_updated > cutoff {
            "unknown"
        } else {
            final_result.unwrap_or("unfinished")
        };
        let class = match first_at_cutoff {
            None => "unfinished",
            Some("cancelled") => "cancelled",
            _ if full => "full",
            _ => "partial",
        };
        if class == "full" {
            let ms = duration.ok_or("missing first result")?;
            let optional = OPTIONAL
                .into_iter()
                .filter(|name| scope.contains(name))
                .collect();
            let failed = first == Some("failure");
            aggregate.add(ms, failed);
            scopes.entry(optional).or_default().add(ms, failed);
        } else {
            *attrition.entry(class).or_default() += 1;
        }
        reruns += usize::from(latest > 1);
        *finals.entry(at_cutoff).or_default() += 1;
        output.push(
            json!({"id":run.id, "head":run.head, "scope":scope, "classification":class,
            "firstConclusion":first, "durationMs":duration,
            "jobWallMs":(class == "full").then_some(last - run.created),
            "finalAtCutoff":at_cutoff,
            "latest":{"attempt":latest, "conclusion":final_result, "updatedMs":final_updated}}),
        );
    }
    let aggregate = aggregate.stats();
    let scopes: Vec<_> = scopes
        .into_iter()
        .map(|(optional, cohort)| {
            let mut stats = cohort.stats();
            stats["optional"] = json!(optional);
            stats
        })
        .collect();
    // A large mixed cohort cannot establish the sample size of a quiet scope.
    let mut status = &aggregate["status"];
    for scope in &scopes {
        if scope["status"] == "incomplete" || status == "needs-review" {
            status = &scope["status"];
        }
    }
    // These endpoints establish the PR head and actual timings. They do not
    // attest the workflow revision GitHub loaded from a synthetic merge.
    Ok(
        json!({"status":"incomplete", "blocker":"executed workflow revision unverified",
        "timingStatus":status, "window":window, "cutoffMs":cutoff, "denominator":rows.len(),
        "aggregate":aggregate, "scopes":scopes, "attrition":attrition, "rerunsNow":reruns,
        "finalResultsAtCutoff":finals, "rows":output}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64, updated: u64, result: &str) -> Value {
        let head = "a".repeat(40);
        let run = json!({"id":id, "head_sha":head, "event":"pull_request", "path":".github/workflows/gate.yml",
            "run_attempt":1, "status":"completed", "conclusion":result, "created_at":10_000, "updated_at":updated,
            "display_title":"untrusted-text"});
        let mut jobs = Vec::new();
        for name in [
            "plan",
            "static",
            "browser",
            "api",
            "unit",
            "workers",
            "workers-api-parallel",
            "cutover-ordering",
            "ios",
        ] {
            let mut job = json!({"id":id*100+jobs.len() as u64, "run_id":id, "head_sha":head, "run_attempt":1,
                "name":name, "status":"completed", "conclusion":"success", "runner_id":12,
                "started_at":20_000, "completed_at":90_000});
            match name {
                "plan" | "static" | "browser" => (),
                "ios" => {
                    job["conclusion"] = json!("skipped");
                    job["runner_id"] = Value::Null;
                }
                _ => {
                    let outcome = if name == "api" { result } else { "success" };
                    job["name"] = json!(format!("database-lanes ({name})"));
                    job["conclusion"] = json!(outcome);
                    job["steps"] = json!([{"name":format!("Database lane {name}"), "status":"completed", "conclusion":outcome}]);
                }
            }
            jobs.push(job);
        }
        json!({"listing":run, "attempt":run, "jobs":jobs})
    }

    #[test]
    fn later_green_does_not_replace_first_failure_or_mix_optional_scopes() {
        let mut failed = row(1, 190_000, "failure");
        failed["listing"]["run_attempt"] = json!(2);
        failed["listing"]["conclusion"] = json!("success");
        failed["listing"]["updated_at"] = json!(210_000);
        let mut mobile = row(2, 100_000, "success");
        // The listing can trail the completed attempt even without a rerun.
        mobile["listing"]["updated_at"] = json!(99_000);
        mobile["jobs"][8]["conclusion"] = json!("success");
        mobile["jobs"][8]["runner_id"] = json!(12);
        let output = report(&json!({"window":[10_000,210_000],"rows":[failed,mobile]})).unwrap();
        assert_eq!(
            output["aggregate"],
            json!({"n":2,"p50Ms":90_000,"p95Ms":180_000,
            "failedFirst":1,"shortfall":38,"status":"incomplete"})
        );
        assert_eq!(output["scopes"][0]["optional"], json!([]));
        assert_eq!(output["scopes"][0]["p50Ms"], 180_000);
        assert_eq!(output["scopes"][1]["optional"], json!(["ios"]));
        assert_eq!(output["scopes"][1]["shortfall"], 39);
        assert_eq!(output["rerunsNow"], 1);
        assert_eq!(output["finalResultsAtCutoff"]["success"], 2);
        assert_eq!(output["rows"][0]["firstConclusion"], "failure");
        assert_eq!(output["rows"][0]["durationMs"], 180_000);
        assert_eq!(output["rows"][0]["jobWallMs"], 80_000);
        assert_eq!(output["rows"][0]["latest"]["attempt"], 2);
        assert_eq!(output["rows"][1]["latest"]["updatedMs"], 100_000);
        assert!(!output.to_string().contains("untrusted-text"));
    }

    #[test]
    fn later_rerun_cannot_establish_the_final_state_at_cutoff() {
        let mut run = row(1, 100_000, "failure");
        run["listing"]["run_attempt"] = json!(2);
        run["listing"]["conclusion"] = json!("success");
        run["listing"]["updated_at"] = json!(200_001);
        let report = report(&json!({"window":[1,200_000],"rows":[run]})).unwrap();
        assert_eq!(report["aggregate"]["failedFirst"], 1);
        assert_eq!(report["rows"][0]["finalAtCutoff"], "unknown");
        assert_eq!(report["rows"][0]["latest"]["conclusion"], "success");
        assert_eq!(report["finalResultsAtCutoff"]["unknown"], 1);
        assert_eq!(report["finalResultsAtCutoff"]["unfinished"], 0);
    }

    #[test]
    fn skipped_matrix_or_step_cancellations_and_late_results_are_attrition() {
        let mut docs = row(1, 100_000, "success");
        let jobs = docs["jobs"].as_array_mut().unwrap();
        jobs.truncate(4);
        jobs[3]["name"] = json!("database-lanes (${{ matrix.group }})");
        for job in &mut jobs[1..] {
            job["conclusion"] = json!("skipped");
            job["runner_id"] = Value::Null;
        }
        let mut stale = row(2, 100_000, "failure");
        stale["jobs"][3]["steps"][0]["conclusion"] = json!("skipped");
        let mut interrupted = row(6, 100_000, "failure");
        interrupted["jobs"][8]["runner_id"] = json!(12);
        interrupted["jobs"][8]["conclusion"] = json!("cancelled");
        let mut running = row(5, 95_000, "success");
        for key in ["listing", "attempt"] {
            running[key]["status"] = json!("in_progress");
            running[key]["conclusion"] = Value::Null;
        }
        running["jobs"] = json!([]);
        let mut late = row(4, 100_001, "failure");
        late["listing"]["run_attempt"] = json!(2);
        late["listing"]["conclusion"] = json!("success");
        late["listing"]["updated_at"] = json!(110_000);
        let output = report(&json!({"window":[1,100_000],"rows":[docs,stale,
            row(3,100_000,"cancelled"),late,running,interrupted]}))
        .unwrap();
        assert_eq!(output["denominator"], 6);
        assert_eq!(
            output["attrition"],
            json!({"partial":3,"cancelled":1,"unfinished":2})
        );
        assert_eq!(output["aggregate"]["n"], 0);
        assert_eq!(output["aggregate"]["p95Ms"], Value::Null);
        assert_eq!(output["rows"][3]["classification"], "unfinished");
        assert_eq!(output["rows"][3]["firstConclusion"], "failure");
        assert_eq!(output["rows"][3]["durationMs"], 90_001);
        assert_eq!(output["rows"][3]["latest"]["conclusion"], "success");
        assert_eq!(output["rows"][4]["firstConclusion"], Value::Null);
        assert_eq!(output["rows"][4]["durationMs"], Value::Null);
        assert_eq!(output["finalResultsAtCutoff"]["unfinished"], 2);
    }

    #[test]
    fn reject_inconsistent_raw_evidence_even_on_skips() {
        let input = json!({"window":[1,200_000],"rows":[row(1,100_000,"success")]});
        for (path, value) in [
            ("/listing/head_sha", json!("b".repeat(40))),
            ("/listing/id", json!(2)),
            ("/listing/event", json!("push")),
            ("/attempt/run_attempt", json!(2)),
            ("/jobs/8/run_id", json!(2)),
            ("/jobs/8/head_sha", json!("b".repeat(40))),
            ("/jobs/8/run_attempt", json!(2)),
            ("/jobs/8/name", json!("plan")),
            ("/jobs/8/id", json!(100)),
            ("/jobs/8/name", json!("unknown")),
            ("/jobs/2/runner_id", Value::Null),
            ("/jobs/2/started_at", json!(90_001)),
            ("/jobs/2/completed_at", json!(100_001)),
            ("/jobs/3/steps", json!([])),
            ("/jobs/3/steps/0/status", json!("in_progress")),
        ] {
            let mut bad = input.clone();
            *bad["rows"][0].pointer_mut(path).unwrap() = value;
            assert!(report(&bad).is_err(), "{path}");
        }
        let mut claim = input;
        claim["representative"] = json!(true);
        assert!(report(&claim).is_err());
    }

    #[test]
    fn meeting_both_strict_budgets_still_needs_review() {
        let rows: Vec<_> = (1..=40).map(|id| row(id, 130_000, "success")).collect();
        let mut input = json!({"window":[1,200_000], "rows":rows});
        assert_eq!(report(&input).unwrap()["timingStatus"], "unmet");
        for item in input["rows"].as_array_mut().unwrap() {
            item["listing"]["updated_at"] = json!(129_999);
            item["attempt"]["updated_at"] = json!(129_999);
        }
        let output = report(&input).unwrap();
        assert_eq!(output["timingStatus"], "needs-review");
        assert_eq!(output["status"], "incomplete");
        assert!(output["blocker"]
            .as_str()
            .unwrap()
            .contains("workflow revision"));
    }
}
