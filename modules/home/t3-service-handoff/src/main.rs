//! One-shot handoff of a T3 home from the desktop app's own server to T3's
//! background service (`t3 service install`), run by launchd outside T3's
//! process tree. See docs/operations/t3-host.md.
//!
//! `check` reads state and prints what `run` would do; it changes nothing.
//! `run` waits until no thread anywhere on the server is live, asks the desktop
//! app to quit (NSRunningApplication.terminate, the standard quit request;
//! never a signal), sets `localEnvironmentEnabled: false`, installs the
//! service, verifies it, and reopens the desktop as a client. Any failed step
//! after a change rolls back to the desktop hosting the same home. A terminal
//! phase in the state file makes every later start a no-op.

use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod registration;
mod workflows;

// Thread statuses that are not live (T3 0.1.15: OrchestratorMcpThreadStatus is
// "idle" or an OrchestrationV2RunStatus; the live ones are queued, preparing,
// starting, running and waiting). Anything else, or no status, counts as busy.
const SETTLED_STATUSES: [&str; 6] = [
    "idle",
    "completed",
    "interrupted",
    "failed",
    "cancelled",
    "rolled_back",
];
const TERMINAL: [&str; 5] = [
    "completed",
    "rolled_back",
    "rollback_failed",
    "expired",
    "blocked",
];
const SERVICE_LABEL: &str = "com.t3tools.t3code.service";
const QUIET_POLLS: u32 = 3;

#[derive(Default)]
struct Cfg {
    t3: String,
    home: PathBuf,
    bundle_id: String,
    state_dir: PathBuf,
    max_wait_secs: u64,
    poll: Duration,
}

impl Cfg {
    fn userdata(&self, name: &str) -> PathBuf {
        self.home.join("userdata").join(name)
    }
    fn settings_path(&self) -> PathBuf {
        self.userdata("desktop-settings.json")
    }
    fn service_plist(&self) -> PathBuf {
        PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join("Library/LaunchAgents")
            .join(format!("{SERVICE_LABEL}.plist"))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn utc(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn log(msg: &str) {
    println!("{} {msg}", utc(now()));
}

/// Runs a program this process starts, bounded by `timeout`. A child that
/// overruns is stopped by the pid recorded at spawn; nothing else is signalled.
fn run(program: &str, args: &[&str], timeout: Duration) -> Result<(bool, String, String), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let out_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "{program} {} timed out after {timeout:?}",
                args.join(" ")
            ));
        }
        sleep(Duration::from_millis(200));
    };
    Ok((
        status.success(),
        out_reader.join().unwrap_or_default(),
        err_reader.join().unwrap_or_default(),
    ))
}

fn run_ok(program: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    match run(program, args, timeout)? {
        (true, out, _) => Ok(out),
        (false, out, err) => Err(format!(
            "{program} {} failed: {}",
            args.join(" "),
            short(&format!("{out}{err}"))
        )),
    }
}

fn short(s: &str) -> String {
    s.trim()
        .chars()
        .take(400)
        .collect::<String>()
        .replace('\n', " | ")
}

fn t3(cfg: &Cfg, args: &[&str], secs: u64) -> Result<String, String> {
    run_ok(&cfg.t3, args, Duration::from_secs(secs))
}

fn t3_json(cfg: &Cfg, args: &[&str], secs: u64) -> Result<Value, String> {
    let out = t3(cfg, args, secs)?;
    serde_json::from_str(&out).map_err(|e| format!("t3 {}: bad JSON: {e}", args.join(" ")))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// Writes `value` beside `path` and renames it into place.
fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    let tmp = path.with_extension("json.t3-handoff.tmp");
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n";
    fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::File::open(&tmp)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn pid_alive(pid: u64) -> bool {
    run(
        "/bin/ps",
        &["-p", &pid.to_string(), "-o", "pid="],
        Duration::from_secs(10),
    )
    .map(|(ok, out, _)| ok && !out.trim().is_empty())
    .unwrap_or(true)
}

fn desktop_running(cfg: &Cfg) -> bool {
    run(
        "/usr/bin/lsappinfo",
        &["find", &format!("bundleid={}", cfg.bundle_id)],
        Duration::from_secs(10),
    )
    .map(|(_, out, _)| !out.trim().is_empty())
    .unwrap_or(true)
}

/// The live server that owns the home, from its runtime file.
fn live_owner(cfg: &Cfg) -> Option<Value> {
    let rt = read_json(&cfg.userdata("server-runtime.json"))?;
    let pid = rt["pid"].as_u64()?;
    pid_alive(pid).then_some(rt)
}

fn environment_id(cfg: &Cfg) -> Result<String, String> {
    fs::read_to_string(cfg.userdata("environment-id"))
        .map(|s| s.trim().to_string())
        .map_err(|e| format!("environment-id: {e}"))
}

fn local_env_setting(cfg: &Cfg) -> Option<bool> {
    read_json(&cfg.settings_path()).and_then(|v| v["localEnvironmentEnabled"].as_bool())
}

fn projection(cfg: &Cfg, query: &str) -> Result<String, String> {
    run_ok(
        "/usr/bin/sqlite3",
        &[
            "-readonly",
            "-init",
            "/dev/null",
            &cfg.userdata("statev2.sqlite").to_string_lossy(),
            query,
        ],
        Duration::from_secs(30),
    )
}

fn project_roots(cfg: &Cfg) -> Result<Vec<String>, String> {
    let out = projection(
        cfg,
        "select workspace_root from projection_projects where deleted_at is null",
    )?;
    Ok(out
        .lines()
        .map(str::to_string)
        .filter(|l| !l.is_empty())
        .collect())
}

/// Every thread that is live or holds background work, as "project:status".
/// A project that cannot be listed counts as busy.
fn busy_threads(cfg: &Cfg) -> Result<Vec<String>, String> {
    let mut busy = Vec::new();
    let roots = project_roots(cfg)?;
    if roots.is_empty() {
        return Err("no projects could be verified".into());
    }
    for root in roots {
        let name = Path::new(&root)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let threads = match t3_json(
            cfg,
            &[
                "thread",
                "list",
                "--base-dir",
                &cfg.home.to_string_lossy(),
                "--project",
                &root,
                "--json",
            ],
            60,
        ) {
            Ok(v) => v,
            Err(e) => {
                busy.push(format!("{name}:unlisted ({e})"));
                continue;
            }
        };
        let Some(threads) = threads.as_array() else {
            busy.push(format!("{name}:unparseable thread list"));
            continue;
        };
        for t in threads {
            let status = t["status"].as_str().unwrap_or("missing");
            let bg = t["pendingBackgroundTasks"].as_array().map_or(0, Vec::len);
            // Fail closed: only a known settled status counts as quiet.
            if !quiet(t) {
                busy.push(format!(
                    "{name}:{status}{}",
                    if bg > 0 {
                        format!("+bg{bg}")
                    } else {
                        String::new()
                    }
                ));
            }
        }
    }
    Ok(busy)
}

fn quiet(thread: &Value) -> bool {
    thread["status"]
        .as_str()
        .is_some_and(|s| SETTLED_STATUSES.contains(&s))
        && thread["pendingBackgroundTasks"]
            .as_array()
            .is_some_and(Vec::is_empty)
        && thread["blockedOnThreadWait"] == false
        && thread["waitingForInput"] == false
}

fn request_desktop_quit(cfg: &Cfg) -> Result<String, String> {
    let script = format!(
        "ObjC.import('AppKit'); const a = $.NSRunningApplication.runningApplicationsWithBundleIdentifier('{}'); \
         const r = []; for (let i = 0; i < a.count; i++) r.push(a.objectAtIndex(i).terminate); r.join(',')",
        cfg.bundle_id
    );
    run_ok(
        "/usr/bin/osascript",
        &["-l", "JavaScript", "-e", &script],
        Duration::from_secs(30),
    )
    .map(|s| s.trim().to_string())
}

fn wait_for(secs: u64, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        if done() {
            return true;
        }
        sleep(Duration::from_secs(2));
    }
    done()
}

fn open_desktop(cfg: &Cfg) -> Result<(), String> {
    run_ok(
        "/usr/bin/open",
        &["-b", &cfg.bundle_id],
        Duration::from_secs(60),
    )
    .map(|_| ())
}

/// The service's plist is removed and launchd no longer has the job.
fn service_gone(cfg: &Cfg) -> bool {
    !cfg.service_plist().exists()
        && run(
            "/bin/launchctl",
            &["print", &format!("gui/{}/{SERVICE_LABEL}", uid())],
            Duration::from_secs(10),
        )
        .is_ok_and(|(ok, _, _)| !ok)
}

fn uid() -> String {
    run_ok("/usr/bin/id", &["-u"], Duration::from_secs(5))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// pids of `root` and its descendants, from the process table (read only).
fn process_tree(root: u64) -> Vec<u64> {
    let table = run_ok(
        "/bin/ps",
        &["-A", "-o", "pid=,ppid="],
        Duration::from_secs(10),
    )
    .unwrap_or_default();
    let pairs: Vec<(u64, u64)> = table
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace().map(|n| n.parse::<u64>().ok());
            Some((it.next()??, it.next()??))
        })
        .collect();
    let mut tree = vec![root];
    let mut i = 0;
    while i < tree.len() {
        let parent = tree[i];
        tree.extend(
            pairs
                .iter()
                .filter(|(_, pp)| *pp == parent)
                .map(|(p, _)| *p),
        );
        i += 1;
    }
    tree
}

/// Listening TCP addresses of the given processes.
fn listeners(pids: &[u64]) -> Result<Vec<String>, String> {
    let list = pids
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    // lsof exits 1 when any listed pid has gone (a provider's short-lived
    // tool child) even after printing the rest, so its status is not used;
    // the caller requires a listener on the server's port instead.
    let (_, out, _) = run(
        "/usr/sbin/lsof",
        &["-nP", "-a", "-p", &list, "-iTCP", "-sTCP:LISTEN", "-Fn"],
        Duration::from_secs(20),
    )?;
    Ok(out
        .lines()
        .filter_map(|l| l.strip_prefix('n'))
        .map(str::to_string)
        .collect())
}

fn is_loopback(addr: &str) -> bool {
    addr.starts_with("127.") || addr.starts_with("[::1]:") || addr.starts_with("localhost:")
}

/// Local ownership checks shared with the read-only workflow check.
fn local_service(cfg: &Cfg, rt: &Value) -> Result<Vec<String>, String> {
    let mut ev = Vec::new();
    if rt["serviceManaged"] != json!(true) {
        return Err(format!(
            "the live server (pid {}) is not service-managed",
            rt["pid"]
        ));
    }
    let pid = rt["pid"].as_u64().unwrap_or(0);
    ev.push(format!(
        "server pid {pid} serviceManaged=true port={} version={}",
        rt["port"], rt["serverVersion"]
    ));
    let print = run_ok(
        "/bin/launchctl",
        &["print", &format!("gui/{}/{SERVICE_LABEL}", uid())],
        Duration::from_secs(10),
    )?;
    if !print.contains("state = running") {
        return Err("launchd job is not running".into());
    }
    let job_pid = print
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("pid = ")
                .and_then(|p| p.trim().parse::<u64>().ok())
        })
        .ok_or("launchd job has no pid")?;
    let keepalive = run_ok(
        "/usr/bin/plutil",
        &[
            "-extract",
            "KeepAlive",
            "raw",
            "-o",
            "-",
            &cfg.service_plist().to_string_lossy(),
        ],
        Duration::from_secs(5),
    )
    .unwrap_or_default();
    if keepalive.trim() != "true" {
        return Err(format!(
            "service KeepAlive is {:?}, not true",
            keepalive.trim()
        ));
    }
    let tree = process_tree(job_pid);
    if !tree.contains(&pid) {
        return Err(format!(
            "server pid {pid} is not under the launchd job (pid {job_pid})"
        ));
    }
    ev.push(format!(
        "launchd gui/{}/{SERVICE_LABEL} running, job pid {job_pid}, KeepAlive={}",
        uid(),
        keepalive.trim()
    ));
    let port_s = rt["port"]
        .as_u64()
        .ok_or("server-runtime.json has no port")?
        .to_string();
    // Positive evidence only: an lsof failure or an empty answer proves nothing.
    let addrs = listeners(&tree)?;
    if !addrs.iter().any(|a| a.ends_with(&format!(":{port_s}"))) {
        return Err(format!("lsof shows no service listener on port {port_s}"));
    }
    if let Some(open) = addrs.iter().find(|a| !is_loopback(a)) {
        return Err(format!("service tree listens on non-loopback {open}"));
    }
    ev.push(format!("service tree listeners: {}", addrs.join(" ")));
    let owners = run_ok(
        "/usr/sbin/lsof",
        &["-nP", &format!("-iTCP:{port_s}"), "-sTCP:LISTEN", "-t"],
        Duration::from_secs(20),
    )?;
    let owners: Vec<&str> = owners.split_whitespace().collect();
    if owners.is_empty() || owners.iter().any(|p| p.parse::<u64>().ok() != Some(pid)) {
        return Err(format!(
            "port {port_s} has listeners other than the service: {owners:?}"
        ));
    }
    ev.push(format!("only pid {pid} listens on port {port_s}"));
    Ok(ev)
}

/// The service checks. Ok carries the evidence lines; Err the first failure.
fn verify_service(cfg: &Cfg, env_id: &str) -> Result<Vec<String>, String> {
    let rt = live_owner(cfg).ok_or("no live server owns the T3 home")?;
    let mut ev = local_service(cfg, &rt)?;
    if environment_id(cfg)? != env_id {
        return Err("environment id changed".into());
    }
    ev.push("environment id unchanged".into());
    let connect = t3_json(cfg, &["connect", "status", "--json"], 60)?;
    let reach = connect["reachability"]["status"]
        .as_str()
        .unwrap_or("unknown");
    if reach != "reachable" {
        return Err(format!("T3 Connect reachability is {reach}"));
    }
    ev.push(format!(
        "T3 Connect reachable, {} connections, {}",
        connect["reachability"]["readyConnections"], connect["reachability"]["protocol"]
    ));
    let roots = project_roots(cfg)?;
    for root in &roots {
        t3_json(cfg, &["thread", "list", "--project", root, "--json"], 60)?;
    }
    ev.push(format!(
        "{} projects listed through the service",
        roots.len()
    ));
    Ok(ev)
}

/// Evidence that the reopened desktop is a client of this environment: a
/// desktop session connected since it opened. A saved-environment record is
/// not evidence on its own; it can be stale.
fn attachment(cfg: &Cfg, since: u64) -> Option<String> {
    let since = utc(since);
    let sessions = t3_json(cfg, &["auth", "session", "list", "--json"], 60).ok()?;
    // `connected` reads false even for the desktop that hosts the server
    // (0.1.16, 2026-12-13), so a connect time after the reopen is the evidence.
    sessions.as_array().into_iter().flatten().find_map(|s| {
        let desktop = s["client"]["deviceType"] == json!("desktop");
        let recent = s["lastConnectedAt"]
            .as_str()
            .is_some_and(|t| t >= since.as_str());
        (desktop && recent).then(|| {
            format!(
                "desktop session ({}) connected at {}",
                s["client"]["label"], s["lastConnectedAt"]
            )
        })
    })
}

struct Handoff {
    cfg: Cfg,
    path: PathBuf,
    st: Value,
}

impl Handoff {
    fn set(&mut self, key: &str, value: Value) {
        self.st[key] = value;
    }
    fn save(&mut self) {
        self.st["updatedAt"] = json!(utc(now()));
        if let Err(e) = write_json_atomic(&self.path, &self.st) {
            log(&format!("could not save state: {e}"));
        }
    }
    fn phase(&mut self, phase: &str, detail: &str) {
        log(&format!("phase {phase}: {detail}"));
        self.set("phase", json!(phase));
        self.set("detail", json!(detail));
        self.save();
    }
    fn env_id(&self) -> String {
        self.st["environmentId"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn wait_loop(&mut self) {
        let armed = self.st["armedAt"].as_u64().unwrap_or_else(now);
        let mut quiet = 0;
        let mut free = 0;
        loop {
            if now() > armed + self.cfg.max_wait_secs {
                return self.phase(
                    "expired",
                    "no safe window before expiry; nothing was changed",
                );
            }
            let desktop = desktop_running(&self.cfg);
            let owner = live_owner(&self.cfg);
            match (&owner, desktop) {
                (Some(rt), _) if rt["serviceManaged"] == json!(true) => {
                    return self.phase(
                        "blocked",
                        "a background service already owns the T3 home; nothing was changed",
                    );
                }
                (Some(_), true) => {
                    free = 0;
                    match busy_threads(&self.cfg) {
                        Ok(b) if b.is_empty() => quiet += 1,
                        Ok(mut b) => {
                            // Threads list newest first; sort so an unchanged
                            // set is not logged again.
                            b.sort();
                            if quiet > 0 || self.st["lastBusy"] != json!(b) {
                                log(&format!("busy: {}", b.join(", ")));
                            }
                            self.set("lastBusy", json!(b));
                            quiet = 0;
                        }
                        Err(e) => {
                            log(&format!("busy check failed: {e}"));
                            quiet = 0;
                        }
                    }
                    if quiet >= QUIET_POLLS && self.st["quitRequestedAt"].is_null() {
                        if let Some(done) = self.request_quit() {
                            return done;
                        }
                    }
                }
                (Some(_), false) => {
                    // A server without the desktop app (t3 serve, or the app
                    // mid-exit): not ours to replace.
                    (quiet, free) = (0, 0);
                }
                (None, running) => {
                    quiet = 0;
                    // Desktop quit by hand, or relaunched remote-only after the
                    // Local environment toggle. Two polls apart, so an update
                    // relaunch in flight is not mistaken for either.
                    let toggled = running && local_env_setting(&self.cfg) == Some(false);
                    if !running || toggled {
                        free += 1;
                        if free >= 2 {
                            log(if toggled {
                                "Local environment was turned off; switching"
                            } else {
                                "desktop is quit and the home is free; switching"
                            });
                            return self.switch(running);
                        }
                    } else {
                        free = 0;
                    }
                }
            }
            self.save();
            sleep(self.cfg.poll);
        }
    }

    /// Re-checks, asks the desktop to quit once, and switches if it did.
    fn request_quit(&mut self) -> Option<()> {
        match busy_threads(&self.cfg) {
            Ok(b) if b.is_empty() => {}
            _ => return None,
        }
        log("quiet window confirmed; asking T3 Code to quit (NSRunningApplication.terminate)");
        self.set("quitRequestedAt", json!(now()));
        self.save();
        match request_desktop_quit(&self.cfg) {
            Ok(r) => log(&format!("terminate returned [{r}]")),
            Err(e) => log(&format!("quit request failed: {e}")),
        }
        let cfg = &self.cfg;
        if wait_for(180, || !desktop_running(cfg) && live_owner(cfg).is_none()) {
            log("desktop and its server have exited");
            self.switch(false);
            return Some(());
        }
        log("desktop did not quit; waiting for a manual quit or the Local environment toggle");
        self.set("detail", json!("quit request not honoured; the switch runs when T3 Code is quit or Local environment is turned off"));
        None
    }

    fn switch(&mut self, desktop_toggled: bool) {
        self.phase("switching", "starting the switch");
        if !desktop_toggled {
            let path = self.cfg.settings_path();
            let backup = self.cfg.state_dir.join("desktop-settings.before.json");
            let mut doc = if path.exists() {
                match read_json(&path) {
                    Some(doc) if doc.is_object() => doc,
                    _ => {
                        // Never replace settings we cannot read. Nothing has
                        // changed but the quit: give the app its home back.
                        let _ = open_desktop(&self.cfg);
                        return self.phase(
                            "blocked",
                            "desktop-settings.json is not a readable JSON object; left untouched and T3 Code reopened",
                        );
                    }
                }
            } else {
                json!({})
            };
            if path.exists() {
                if let Err(e) = fs::copy(&path, &backup) {
                    return self.rollback(&format!("could not back up desktop settings: {e}"));
                }
            }
            doc["localEnvironmentEnabled"] = json!(false);
            if let Err(e) = write_json_atomic(&path, &doc) {
                return self.rollback(&format!("could not write desktop settings: {e}"));
            }
            self.set("settingsChanged", json!(true));
            log("desktop settings: localEnvironmentEnabled=false");
        }
        self.set("serviceInstallStarted", json!(true));
        self.save();
        match t3(&self.cfg, &["service", "install"], 600) {
            Ok(out) => log(&format!("t3 service install: {}", short(&out))),
            Err(e) => return self.rollback(&format!("service install failed: {e}")),
        }
        self.finish_switch(desktop_toggled)
    }

    /// Retries the service checks for up to `secs`, logging each new failure.
    fn verify_until(&self, env: &str, secs: u64) -> Result<Vec<String>, String> {
        let mut last = String::new();
        let start = Instant::now();
        loop {
            match verify_service(&self.cfg, env) {
                Ok(ev) => return Ok(ev),
                Err(e) if start.elapsed() < Duration::from_secs(secs) => {
                    if e != last {
                        log(&format!("waiting for service: {e}"));
                        last = e;
                    }
                    sleep(Duration::from_secs(5));
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn finish_switch(&mut self, desktop_running_already: bool) {
        let env = self.env_id();
        let evidence = match self.verify_until(&env, 300) {
            Ok(ev) => ev,
            Err(e) => return self.rollback(&format!("service checks failed: {e}")),
        };
        for line in &evidence {
            log(&format!("check: {line}"));
        }
        self.set("serviceChecks", json!(evidence));
        let opened_at = now();
        if !desktop_running_already {
            if let Err(e) = open_desktop(&self.cfg) {
                return self.rollback(&format!("could not open the desktop: {e}"));
            }
        }
        let cfg = &self.cfg;
        if !wait_for(90, || desktop_running(cfg)) {
            return self.rollback("the desktop did not start");
        }
        // A desktop that refuses the home (it still wants to host) quits on
        // its own; give it time to do that before calling it a client.
        sleep(Duration::from_secs(30));
        if !desktop_running(&self.cfg) {
            return self.rollback("the desktop exited after opening");
        }
        if let Err(e) = self.verify_until(&env, 120) {
            return self.rollback(&format!(
                "service checks failed after the desktop opened: {e}"
            ));
        }
        log("desktop is running as a client of the service");
        self.phase(
            "completed",
            "service owns the T3 home; desktop reopened as a client",
        );
        let mut seen = None;
        for _ in 0..30 {
            seen = attachment(&self.cfg, opened_at);
            if seen.is_some() {
                break;
            }
            sleep(Duration::from_secs(30));
        }
        let note = seen.unwrap_or_else(|| "not observed within 15 minutes".into());
        log(&format!("desktop attachment: {note}"));
        self.set("desktopAttachment", json!(note));
        self.save();
    }

    fn rollback(&mut self, reason: &str) {
        self.phase("rolling_back", reason);
        let cfg = &self.cfg;
        if self.st["serviceInstallStarted"] == json!(true) || cfg.service_plist().exists() {
            match t3(cfg, &["service", "uninstall"], 300) {
                Ok(out) => log(&format!("t3 service uninstall: {}", short(&out))),
                Err(e) => log(&format!("service uninstall: {e}")),
            }
        }
        if !wait_for(60, || service_gone(cfg)) {
            return self.phase(
                "rollback_failed",
                &format!("{reason}; the service is still installed ({SERVICE_LABEL})"),
            );
        }
        if !wait_for(120, || {
            live_owner(cfg).is_none_or(|rt| rt["serviceManaged"] != json!(true))
        }) {
            return self.phase(
                "rollback_failed",
                &format!("{reason}; the service still owns the home"),
            );
        }
        if desktop_running(cfg) && live_owner(cfg).is_none() {
            // A client-only desktop of our own making: quit it so the restored
            // setting is read at its next start.
            let _ = request_desktop_quit(cfg);
            if !wait_for(120, || !desktop_running(cfg)) {
                // Still rolling_back (a restart resumes here): the setting can
                // only change while the app is quit, so wait for a manual quit.
                log("the client desktop did not quit; waiting up to 24 h for it to be quit");
                // Turning Local environment back on also ends the wait: the
                // app relaunches as host, which is the rollback's goal.
                let hosting =
                    || live_owner(cfg).is_some_and(|rt| rt["serviceManaged"] != json!(true));
                if !wait_for(86_400, || !desktop_running(cfg) || hosting()) {
                    // Not terminal: the next start (login) resumes the rollback.
                    log("the client desktop is still open; the rollback resumes at the next start");
                    return;
                }
            }
        }
        let path = cfg.settings_path();
        if let Some(mut doc) = read_json(&path) {
            if let Some(obj) = doc.as_object_mut() {
                obj.remove("localEnvironmentEnabled");
            }
            if let Err(e) = write_json_atomic(&path, &doc) {
                return self.phase(
                    "rollback_failed",
                    &format!("{reason}; could not restore desktop settings: {e}"),
                );
            }
        }
        if !desktop_running(cfg) {
            let _ = open_desktop(cfg);
        }
        let env = self.env_id();
        if wait_for(180, || {
            live_owner(cfg).is_some_and(|rt| rt["serviceManaged"] != json!(true))
                && environment_id(cfg).ok().as_deref() == Some(env.as_str())
        }) {
            self.phase(
                "rolled_back",
                &format!("{reason}; the desktop hosts the T3 home again"),
            )
        } else {
            self.phase(
                "rollback_failed",
                &format!("{reason}; the desktop did not take the home back"),
            )
        }
    }
}

/// Read-only preflight shared by `check` and `run`.
fn preflight(cfg: &Cfg) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    let cli = t3(cfg, &["--version"], 60)?;
    let app_version = cli.trim().trim_start_matches("t3 v").to_string();
    lines.push(format!("launcher {} reports {}", cfg.t3, cli.trim()));
    if cfg.service_plist().exists() {
        return Err(format!("{} already exists", cfg.service_plist().display()));
    }
    let env = environment_id(cfg)?;
    lines.push(format!("environment id {}…", &env[..env.len().min(8)]));
    match live_owner(cfg) {
        Some(rt) => {
            if rt["serverVersion"].as_str() != Some(app_version.as_str()) {
                return Err(format!(
                    "server version {} differs from launcher {app_version}",
                    rt["serverVersion"]
                ));
            }
            lines.push(format!(
                "owner pid {} port {} serviceManaged={}",
                rt["pid"], rt["port"], rt["serviceManaged"]
            ));
        }
        None => lines.push("no live server owns the home".into()),
    }
    lines.push(format!("desktop running: {}", desktop_running(cfg)));
    lines.push(format!(
        "localEnvironmentEnabled: {:?}",
        local_env_setting(cfg)
    ));
    let busy = busy_threads(cfg)?;
    lines.push(format!(
        "busy threads now: {}",
        if busy.is_empty() {
            "none".into()
        } else {
            busy.join(", ")
        }
    ));
    Ok(lines)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|mode| mode == "workflows") {
        match workflows::check(&args[2..]) {
            Ok(message) => println!("{message}"),
            Err(reason) => {
                eprintln!("blocked: {reason}");
                std::process::exit(1);
            }
        }
        return;
    }
    let get = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let mode = args.get(1).cloned().unwrap_or_default();
    let (Some(t3), Some(home), Some(bundle_id), Some(state_dir), Some(hours)) = (
        get("--t3"),
        get("--home"),
        get("--bundle-id"),
        get("--state-dir"),
        get("--max-wait-hours"),
    ) else {
        eprintln!("usage: t3-service-handoff check|run --t3 PATH --home DIR --bundle-id ID --state-dir DIR --max-wait-hours N");
        std::process::exit(2);
    };
    let cfg = Cfg {
        t3,
        home: home.into(),
        bundle_id,
        state_dir: state_dir.into(),
        max_wait_secs: hours.parse::<u64>().unwrap_or(48) * 3600,
        poll: Duration::from_secs(
            get("--poll-seconds")
                .and_then(|s| s.parse().ok())
                .unwrap_or(60),
        ),
    };
    let path = cfg.state_dir.join("state.json");
    let existing = read_json(&path);
    let phase = existing
        .as_ref()
        .and_then(|s| s["phase"].as_str().map(str::to_string))
        .unwrap_or_default();

    if mode == "check" {
        println!(
            "state: {}",
            if phase.is_empty() {
                "not armed yet".into()
            } else {
                phase.clone()
            }
        );
        match preflight(&cfg) {
            Ok(lines) => lines.iter().for_each(|l| println!("ok: {l}")),
            Err(e) => {
                println!("blocked: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if mode != "run" {
        eprintln!("unknown mode {mode:?}");
        std::process::exit(2);
    }
    if TERMINAL.contains(&phase.as_str()) {
        log(&format!("inert: handoff already ended in phase {phase}"));
        return;
    }
    if let Err(e) = fs::create_dir_all(&cfg.state_dir) {
        log(&format!("state dir: {e}"));
        std::process::exit(1);
    }
    let mut h = Handoff {
        cfg,
        path,
        st: existing.unwrap_or_else(|| json!({})),
    };
    if matches!(phase.as_str(), "switching" | "rolling_back") {
        // Stopped mid-switch (logout, reload). Keep a healthy service, else undo.
        log(&format!("resuming after an interruption in phase {phase}"));
        if phase == "switching" && h.st["serviceInstallStarted"] == json!(true) {
            let running = desktop_running(&h.cfg);
            return h.finish_switch(running);
        }
        return h.rollback("interrupted before the service was verified");
    }
    if h.st["armedAt"].is_null() {
        match preflight(&h.cfg) {
            Ok(lines) => lines.iter().for_each(|l| log(&format!("preflight: {l}"))),
            Err(e) => return h.phase("blocked", &format!("preflight: {e}; nothing was changed")),
        }
        let env = match environment_id(&h.cfg) {
            Ok(env) => env,
            Err(e) => return h.phase("blocked", &e),
        };
        let port = live_owner(&h.cfg).and_then(|rt| rt["port"].as_u64());
        h.set("armedAt", json!(now()));
        h.set("environmentId", json!(env));
        h.set("port", json!(port));
        h.phase("waiting", "armed; waiting for a quiet window");
    }
    h.wait_loop();
}
