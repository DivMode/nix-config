//! Two one-shot, read-only checks. Neither path enters the handoff state machine.
use super::*;

// Project thread lists omit children. Include queued runs, subagents with
// results still in flight and unfinished workflows, without reading payloads.
const WORK: &str = "
    SELECT coalesce(status, '') FROM orchestration_v2_projection_runs
    UNION SELECT coalesce(status, '') FROM orchestration_v2_projection_subagents
    UNION SELECT 'pending' FROM orchestration_v2_projection_subagents
        WHERE completion_delivery_state NOT IN ('acknowledged','delivered','disposed')
    UNION SELECT 'pending' FROM orchestration_v2_projection_runtime_requests
        WHERE resolved_at IS NULL
    UNION SELECT 'pending' FROM workflow_runs
        WHERE status NOT IN ('completed','stopped','skipped','cancelled')";

fn check_quiet(cfg: &Cfg) -> Result<(), &'static str> {
    if !busy_threads(cfg)
        .map_err(|_| "cannot verify all projects")?
        .is_empty()
    {
        return Err("threads are busy or their status is unavailable");
    }
    let states = projection(cfg, WORK).map_err(|_| "cannot verify queued or delegated work")?;
    if !states.lines().all(|s| SETTLED_STATUSES.contains(&s)) {
        return Err("pending work in the T3 journal");
    }
    Ok(())
}

fn process_start(pid: u64) -> Result<u64, &'static str> {
    // The wrapper fixes the locale and time zone for both system tools.
    let when = run_ok(
        "/bin/ps",
        &["-p", &pid.to_string(), "-o", "lstart="],
        Duration::from_secs(5),
    )
    .map_err(|_| "cannot identify the service process")?;
    let epoch = run_ok(
        "/bin/date",
        &["-juf", "%a %b %e %T %Y", when.trim(), "+%s"],
        Duration::from_secs(5),
    )
    .map_err(|_| "cannot date the service process")?;
    epoch.trim().parse().map_err(|_| "invalid process start")
}

fn start_bound(born: u64, installed: u64, reported: &str, clock: u64) -> Result<u64, &'static str> {
    if born <= installed {
        return Err("service predates the installed workflow set");
    }
    // Registration may precede publication of server-runtime.json. Use
    // process birth, excluding the ambiguous second that ps rounds down.
    let stamp = reported
        .strip_suffix('Z')
        .and_then(|s| s.split_once('.'))
        .filter(|(_, ms)| ms.len() == 3 && ms.bytes().all(|b| b.is_ascii_digit()))
        .map(|(s, _)| format!("{s}Z"))
        .ok_or("invalid runtime start")?;
    if stamp < utc(born) || stamp > utc(clock) {
        return Err("stale runtime identity");
    }
    Ok((born + 1) * 1_000_000_000)
}

fn service_pid(rt: &Value) -> Result<u64, &'static str> {
    if rt["serviceManaged"] != true || rt["serverVersion"] != "0.1.16" {
        return Err("expected the managed 0.1.16 service");
    }
    rt["pid"]
        .as_u64()
        .filter(|pid| *pid > 0)
        .ok_or("missing server pid")
}

pub(super) fn check(args: &[String]) -> Result<&'static str, &'static str> {
    const USAGE: &str = "usage: t3-workflows-check quiet|registered";
    let [root, definitions, mode] = args else {
        return Err(USAGE);
    };
    if !matches!(mode.as_str(), "quiet" | "registered") {
        return Err(USAGE);
    }
    let cfg = Cfg {
        t3: format!("{root}/bin/t3"),
        home: root.into(),
        ..Cfg::default()
    };
    let runtime = cfg.userdata("server-runtime.json");
    let rt = read_json(&runtime).ok_or("no runtime record")?;
    let pid = service_pid(&rt)?;
    local_service(&cfg, &rt)
        .map_err(|_| "cannot confirm launchd ownership and exclusive loopback listener")?;
    let result = if mode == "quiet" {
        check_quiet(&cfg)?;
        "quiet snapshot: no pending T3 work"
    } else {
        let installed = fs::metadata(definitions)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .ok_or("cannot date managed definitions")?;
        let since = start_bound(
            process_start(pid)?,
            installed.as_secs(),
            rt["startedAt"].as_str().ok_or("no runtime start")?,
            now(),
        )?;
        let runs = t3_json(
            &cfg,
            &[
                "workflow",
                "list",
                "--base-dir",
                root,
                "--limit",
                "1",
                "--json",
            ],
            10,
        )
        .map_err(|_| "workflow service unavailable")?;
        if !runs.is_array() {
            return Err("invalid workflow service response");
        }
        let end = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "clock error")?;
        registration::check(
            &cfg.userdata("logs"),
            &cfg.home.join("workflows"),
            since,
            end.as_nanos() as u64,
        )?;
        "registered on the managed service: gate-evidence@1 gate-history@1"
    };
    if read_json(&runtime).as_ref() != Some(&rt) {
        return Err("service changed during the check");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_or_disposable_service_cannot_supply_registration() {
        let mut rt = json!({"pid":42,"serverVersion":"0.1.16","serviceManaged":true});
        assert_eq!(service_pid(&rt), Ok(42));
        rt["serverVersion"] = json!("0.1.15");
        assert!(service_pid(&rt).is_err());
        rt["serverVersion"] = json!("0.1.16");
        rt["serviceManaged"] = json!(false);
        assert!(service_pid(&rt).is_err());
        let stamp = "1970-01-01T00:00:09.015Z";
        assert!(start_bound(5, 6, stamp, 20).is_err());
        assert!(start_bound(10, 6, stamp, 20).is_err());
        assert_eq!(start_bound(7, 6, stamp, 20), Ok(8_000_000_000));
    }

    #[test]
    fn an_idle_parent_does_not_settle_a_child_or_a_wait() {
        let idle = json!({"status":"completed","pendingBackgroundTasks":[],
            "blockedOnThreadWait":false,"waitingForInput":false});
        assert!(quiet(&idle));
        for (field, value) in [
            ("status", json!("queued")),
            ("status", json!("running")),
            ("pendingBackgroundTasks", json!([{"status":"running"}])),
            ("pendingBackgroundTasks", Value::Null),
            ("blockedOnThreadWait", json!(true)),
            ("waitingForInput", json!(true)),
        ] {
            let mut active = idle.clone();
            active[field] = value;
            assert!(!quiet(&active), "{field}");
        }
    }
}
