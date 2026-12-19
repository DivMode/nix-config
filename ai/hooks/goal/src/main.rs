//! A goal for one Claude Code session: its Stop hook, and the `claude-goal` CLI.
//!
//! The Stop hook and `claude-goal delegation` (a PreToolUse denial) also
//! enforce the owner's working rules that prose did not hold; see policy.rs.
//!
//! The Stop hook also enforces one rule regardless of any goal: a turn may not
//! end while a background shell is still running unless the final message says
//! `<id>: running` or `<id>: waiting` for it (backticks or bold around the id
//! are fine). A fixed form, because "`<id>` is no longer running" also
//! contains the id and the word. On
//! 2026-12-03 a session reported branches "ready" while its only running shell
//! was a merge queue that had merged none of them; the owner could not tell
//! working from waiting. Shells count, and monitors that run a command; a
//! monitor without one (Claude Code's own artifact connection) does not. A final
//! message absent from the input lets the session stop, like every other doubt
//! below. Claude Code ends a turn after eight blocks in a row with no tool
//! call; one compliant message clears this block, so that cap is left alone.
//!
//! Claude Code's own /goal is a session Stop hook, so it refuses to run under
//! the managed-only hook policy (ai/hooks/default.nix). This is its managed
//! replacement. It is inert unless a goal was armed for the exact session that
//! is stopping, and every doubt resolves to "let the session stop":
//!
//!   hook               Stop handler. Prints one `{"decision":"block"}` only
//!                      when this session has an armed, unexpired goal under
//!                      its continuation cap, nothing is scheduled to wake the
//!                      session, and the new count was saved first.
//!   arm [--once] [--hours N]  Read the condition on stdin. An active goal
//!                      always refuses replacement (exit 3). An ended goal
//!                      leaves a tombstone (event and time only), which also
//!                      refuses the automatic `--once`; the owner's plain arm
//!                      may start a new goal after one ends. Every change to
//!                      a goal file holds one lock, so nothing resurrects one.
//!   status             Show this session's goal.
//!   met EVIDENCE       The condition holds: record the evidence, disarm.
//!   clear REASON       Disarm without meeting it (owner's cancel, dead end).
//!
//! The CLI finds its session through CLAUDE_CODE_SESSION_ID, which Claude Code
//! sets for every command it runs; the hook reads `session_id` from its input.

mod policy;

use serde_json::{json, Value};
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_HOURS: f64 = 24.0;
const MAX_HOURS: f64 = 24.0 * 7.0;
/// Forced continuations per armed goal. Claude Code separately ends a chain of
/// eight blocks that contains no tool call (CLAUDE_CODE_STOP_HOOK_BLOCK_CAP).
const MAX_CONTINUATIONS: i64 = 200;
const MAX_CONDITION: usize = 4000;
/// The supervisor forwards a decision only as one atomic pipe write (macOS
/// PIPE_BUF is 512 bytes), so the whole JSON line must stay under it.
const MAX_OUTPUT: usize = 500;

/// How long the hook waits for another goal command to finish before it lets
/// the session stop uncounted; and how long the CLI waits before giving up.
const HOOK_LOCK_WAIT: Duration = Duration::from_secs(2);
const CLI_LOCK_WAIT: Duration = Duration::from_secs(5);

struct Goal {
    condition: String,
    armed: f64,
    deadline: f64,
    continuations: i64,
}

/// What a session's goal file holds. An ended goal leaves only a tombstone,
/// `{"ended": {"event", "at"}}`: no condition and no evidence, and no top-level
/// `condition`, so a Stop hook from before tombstones (still running in a
/// session that started before activation) reads it as no goal at all.
enum Record {
    Absent,
    Active(Goal),
    Ended { event: String, at: f64 },
    Unreadable,
}

impl Record {
    fn status(&self, session: &str) -> String {
        match self {
            Record::Absent => format!("No goal armed for session {session}."),
            Record::Unreadable => format!("The goal record for session {session} cannot be read."),
            Record::Ended { event, at } => format!("Goal for session {session} ended ({event} at {}).", utc(*at)),
            Record::Active(goal) => format!(
                "Goal for session {session}, until {}, {}/{MAX_CONTINUATIONS} forced continuations used:\n{}",
                utc(goal.deadline),
                goal.continuations,
                goal.condition
            ),
        }
    }
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// UTC "YYYY-MM-DD HH:MM" without a date library (days-to-civil, Howard Hinnant).
fn utc(seconds: f64) -> String {
    let seconds = seconds as i64;
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} UTC", rest / 3600, rest % 3600 / 60)
}

fn state_directory() -> Option<PathBuf> {
    let base = match std::env::var("XDG_STATE_HOME") {
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => PathBuf::from(std::env::var("HOME").ok().filter(|h| !h.is_empty())?).join(".local/state"),
    };
    base.is_absolute().then(|| base.join("claude-goals"))
}

fn valid_session(session: &str) -> bool {
    let mut chars = session.chars();
    session.len() <= 128
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn goal_path(directory: &Path, session: &str) -> Option<PathBuf> {
    valid_session(session).then(|| directory.join(format!("{session}.json")))
}

fn parse_goal(value: &Value) -> Option<Goal> {
    let condition = value.get("condition")?.as_str()?.to_string();
    if condition.trim().is_empty() {
        return None;
    }
    Some(Goal {
        condition,
        armed: value.get("armed").and_then(Value::as_f64).unwrap_or(0.0),
        deadline: value.get("deadline")?.as_f64()?,
        continuations: value.get("continuations")?.as_i64()?,
    })
}

fn read_record(path: &Path) -> Record {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Record::Absent,
        Err(_) => return Record::Unreadable,
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Record::Unreadable;
    };
    if let Some(end) = value.get("ended") {
        return match (end.get("event").and_then(Value::as_str), end.get("at").and_then(Value::as_f64)) {
            (Some(event), Some(at)) => Record::Ended { event: event.to_string(), at },
            _ => Record::Unreadable,
        };
    }
    parse_goal(&value).map_or(Record::Unreadable, Record::Active)
}

/// The armed goal the hook enforces, or None for anything else.
fn read_goal(path: &Path) -> Option<Goal> {
    match read_record(path) {
        Record::Active(goal) => Some(goal),
        _ => None,
    }
}

/// Every change to a goal file happens while holding this lock, after any
/// stdin is read: arm's check and write, met and clear, and the hook's
/// continuation count and expiry. Without it a hook that read the goal before
/// a `clear` could write the count back and resurrect it. A lock file rather
/// than the directory itself, so the same flock works on every platform. None
/// when it is not free within `wait`.
fn lock(directory: &Path, wait: Duration) -> Option<File> {
    DirBuilder::new().recursive(true).mode(0o700).create(directory).ok()?;
    let file = OpenOptions::new().create(true).append(true).mode(0o600).open(directory.join(".lock")).ok()?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(TryLockError::WouldBlock) if start.elapsed() < wait => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    }
}

fn write_atomically(path: &Path, goal: &Goal) -> std::io::Result<()> {
    write_json(
        path,
        &json!({
            "condition": goal.condition, "armed": goal.armed,
            "deadline": goal.deadline, "continuations": goal.continuations,
        }),
    )
}

fn write_json(path: &Path, body: &Value) -> std::io::Result<()> {
    let directory = path.parent().expect("goal path has a parent");
    let temporary = directory.join(format!(".goal-{}-{}", std::process::id(), now().to_bits()));
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(body.to_string().as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Replace the goal with its tombstone.
fn end_goal(path: &Path, event: &str) -> std::io::Result<()> {
    write_json(path, &json!({"ended": {"event": event, "at": now()}}))
}

fn log(directory: &Path, session: &str, event: &str, detail: Value) {
    let mut entry = json!({"at": utc(now()), "session": session, "event": event});
    if let (Some(entry), Value::Object(detail)) = (entry.as_object_mut(), detail) {
        entry.extend(detail);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(directory.join("log.jsonl")) {
        let _ = writeln!(file, "{entry}");
    }
}

fn block_line(goal: &Goal, count: i64) -> Option<String> {
    let condition = goal.condition.split_whitespace().collect::<Vec<_>>().join(" ");
    let total = condition.chars().count();
    // Shorten a long condition to fit; `claude-goal status` shows all of it.
    let mut keep = total as i64;
    while keep >= 0 {
        let shown = if keep as usize == total {
            condition.clone()
        } else {
            condition.chars().take(keep as usize).collect::<String>().trim_end().to_string() + "…"
        };
        let reason = format!(
            "Goal not met yet (continuation {count}/{MAX_CONTINUATIONS}, until {}): {shown} -- \
             Keep working toward it. When it holds, verify it and run `claude-goal met EVIDENCE`; \
             at a real dead end run `claude-goal clear REASON`. To wait on something, start a \
             background command, Monitor or CronCreate.",
            utc(goal.deadline)
        );
        let line = json!({"decision": "block", "reason": reason}).to_string();
        if forwarded_len(&line) <= MAX_OUTPUT {
            return Some(line);
        }
        keep -= 20;
    }
    None
}

/// Shorten to at most `limit` characters on one line.
fn clip(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    text.chars().take(limit.saturating_sub(1)).collect::<String>().trim_end().to_string() + "…"
}

fn forwarded_len(line: &str) -> usize {
    // Measure the line as the supervisor forwards it: Python's json.dumps
    // writes each non-ASCII character as \uXXXX (a surrogate pair above
    // U+FFFF), so an em dash costs 6 bytes there, not 3.
    line.chars().map(|c| if c.is_ascii() { 1 } else { 6 * c.len_utf16() }).sum()
}

/// A block when a background shell is still running and the final message
/// does not say `<id>: running` or `<id>: waiting` for it. None when every
/// running shell is disclosed, none is running, or there is no final message.
fn unnamed_tasks_line(event: &Value) -> Option<String> {
    let message = event.get("last_assistant_message")?.as_str()?.to_lowercase();
    let disclosed = |id: &str| {
        let id = id.to_lowercase();
        message.match_indices(&id).any(|(at, _)| {
            let rest = message[at + id.len()..].trim_start_matches(['`', '*']);
            let rest = rest.strip_prefix(':').unwrap_or("").trim_start();
            rest.starts_with("running") || rest.starts_with("waiting")
        })
    };
    let started_by_session = |task: &&Value| match task.get("type").and_then(Value::as_str) {
        Some("shell") => true,
        Some("monitor") => task.get("command").and_then(Value::as_str).is_some_and(|c| !c.trim().is_empty()),
        _ => false,
    };
    let unnamed: Vec<(&str, &str)> = event
        .get("background_tasks")
        .and_then(Value::as_array)?
        .iter()
        .filter(started_by_session)
        .filter_map(|task| {
            let id = task.get("id")?.as_str()?.trim();
            let description = task.get("description").and_then(Value::as_str).unwrap_or("");
            (!id.is_empty() && !disclosed(id)).then_some((id, description))
        })
        .collect();
    if unnamed.is_empty() {
        return None;
    }
    let instruction = "Before ending the turn, write for each `<id>: running` or `<id>: waiting`, then \
                       what it is, what it waits on right now and since when. Never call queued or \
                       unmerged work done or ready. If it should not be running, stop it.";
    // Each task with a shortened description, then ids only, then as many ids
    // as fit: the whole line must stay one pipe write as forwarded.
    for (described, shown) in [(true, unnamed.len()), (false, unnamed.len())]
        .into_iter()
        .chain((1..unnamed.len()).rev().map(|n| (false, n)))
    {
        let mut tasks: Vec<String> = unnamed[..shown]
            .iter()
            .map(|(id, description)| {
                if described && !description.is_empty() { format!("{id} ({})", clip(description, 40)) } else { id.to_string() }
            })
            .collect();
        if shown < unnamed.len() {
            tasks.push(format!("and {} more", unnamed.len() - shown));
        }
        let reason = format!(
            "Background shells still running that your final message does not disclose: {}. {instruction}",
            tasks.join(", ")
        );
        let line = json!({"decision": "block", "reason": reason}).to_string();
        if forwarded_len(&line) <= MAX_OUTPUT {
            return Some(line);
        }
    }
    None
}

/// The line to print, or None to let the session stop.
fn hook() -> Option<String> {
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).ok()?;
    let event: Value = serde_json::from_slice(&input).ok()?;
    if event.get("hook_event_name")?.as_str()? != "Stop" {
        return None;
    }
    // Record a Codex usage-limit notice for every session, even one that never delegates again.
    codex_out(event.get("transcript_path").and_then(Value::as_str));
    // A running shell the message hides comes first. The goal step still runs
    // then, so an expired or capped goal is disarmed; it never blocks while a
    // background task is pending, so the two blocks cannot both apply.
    if let Some(line) = unnamed_tasks_line(&event) {
        let _ = goal_line(&event);
        return Some(line);
    }
    // The owner's rules come before the goal, which would otherwise count a
    // continuation it never sent.
    policy_line(&event).or_else(|| goal_line(&event))
}

/// A block for a final message that asks the owner, or proposes a change the
/// turn never made. At most once per stop: never while a Stop block is
/// already being answered.
fn policy_line(event: &Value) -> Option<String> {
    if event.get("stop_hook_active").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    let message = event.get("last_assistant_message")?.as_str()?;
    // Work still running will wake the session; its report is not a stop.
    let pending = |key: &str| event.get(key).and_then(Value::as_array).is_some_and(|a| !a.is_empty());
    let waiting = pending("background_tasks") || pending("session_crons");
    let reason = if policy::asks_owner(message) {
        policy::ASKS_REASON
    } else if !waiting && policy::recommends_without_acting(message, event.get("transcript_path")?.as_str()?) {
        policy::RECOMMENDS_REASON
    } else {
        return None;
    };
    Some(json!({"decision": "block", "reason": reason}).to_string())
}

const CODEX_OUT: &str = "codex-out.json";

/// Seconds east of UTC, from the system's own clock settings.
fn local_offset() -> Option<i64> {
    let output = std::process::Command::new("/bin/date").arg("+%z").output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let sign = match text.get(..1)? {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let (hours, minutes): (i64, i64) = (text.get(1..3)?.parse().ok()?, text.get(3..5)?.parse().ok()?);
    Some(sign * (hours * 3600 + minutes * 60))
}

/// Whether Codex is out of usage now. A notice in any Claude session counts
/// until the reset it names: this session's own, and every other session's
/// through `codex-out.json`, because a session told to work on Opus never
/// tries Codex itself (a 1263 lead's Opus delegation was refused at
/// 2026-12-13 04:15Z while four other sessions held notices). A notice whose
/// time cannot be read counts in its own session for the longest quota
/// window. Writes race harmlessly: each writer stores a reset still ahead.
fn codex_out(transcript: Option<&str>) -> bool {
    let current = now() as i64;
    let directory = state_directory();
    let notices = transcript.map(policy::usage_limit_notices).unwrap_or_default();
    if !notices.is_empty() {
        // Unknown offset: read the time as UTC, at most 14 hours off.
        let offset = local_offset().unwrap_or(0);
        let mut until = None;
        let mut unreadable = false;
        for notice in &notices {
            match policy::quota_reset(notice, offset) {
                Some(reset) if reset > current => until = until.max(Some(reset)),
                Some(_) => {}
                None if notice.at.is_none_or(|at| current < at + 8 * 86_400) => unreadable = true,
                None => {}
            }
        }
        if let Some(until) = until {
            if let Some(directory) = &directory {
                if shared_codex_out(directory).is_none_or(|known| known < until)
                    && DirBuilder::new().recursive(true).mode(0o700).create(directory).is_ok()
                {
                    let _ = write_json(&directory.join(CODEX_OUT), &json!({"until": until}));
                }
            }
            return true;
        }
        if unreadable {
            return true;
        }
    }
    directory.and_then(|directory| shared_codex_out(&directory)).is_some_and(|known| known > current)
}

fn shared_codex_out(directory: &Path) -> Option<i64> {
    serde_json::from_str::<Value>(&fs::read_to_string(directory.join(CODEX_OUT)).ok()?).ok()?.get("until")?.as_i64()
}

/// The PreToolUse denial for a delegation that ignores the owner's choice of
/// worker, effort or fast mode; None lets the call through.
fn delegation() -> Option<String> {
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).ok()?;
    let event: Value = serde_json::from_slice(&input).ok()?;
    if event.get("hook_event_name")?.as_str()? != "PreToolUse"
        || event.get("tool_name")?.as_str()? != "mcp__t3-code__delegate_task"
    {
        return None;
    }
    // A transcript that was named but cannot be read lets the call through.
    let transcript = event.get("transcript_path").and_then(Value::as_str);
    let owner = policy::owner_messages_from(transcript)?;
    let reason = policy::delegation_denial(event.get("tool_input")?, &owner, codex_out(transcript))?;
    Some(
        json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny",
                                       "permissionDecisionReason": reason}})
        .to_string(),
    )
}

/// The armed goal's block, or None.
fn goal_line(event: &Value) -> Option<String> {
    let directory = state_directory()?;
    let session = event.get("session_id")?.as_str()?;
    let path = goal_path(&directory, session)?;
    // Sessions without a goal never touch the lock.
    read_goal(&path)?;
    // Another goal command holds the lock: let the session stop uncounted
    // rather than outwait the client's hook timeout. Read again under it, so a
    // goal met or cleared meanwhile is never written back.
    let _lock = lock(&directory, HOOK_LOCK_WAIT)?;
    let goal = read_goal(&path)?;
    let expired = now() >= goal.deadline;
    if expired || goal.continuations >= MAX_CONTINUATIONS {
        let event = if expired { "expired" } else { "capped" };
        end_goal(&path, event).ok()?;
        log(&directory, session, event, json!({"continuations": goal.continuations}));
        return None;
    }
    // Something is scheduled to wake this session: let it idle until then
    // rather than forcing a busy wait.
    let pending = |key: &str| event.get(key).and_then(Value::as_array).is_some_and(|a| !a.is_empty());
    if pending("background_tasks") || pending("session_crons") {
        return None;
    }
    let count = goal.continuations + 1;
    let line = block_line(&goal, count)?;
    // Count first: a block that could not be recorded is never sent.
    write_atomically(&path, &Goal { continuations: count, ..goal }).ok()?;
    log(&directory, session, "continued", json!({"continuations": count}));
    Some(line)
}

fn fail(message: &str) -> ! {
    eprintln!("claude-goal: {message}");
    exit(1)
}

/// Under the lock: return to arm, or refuse with exit 3. An active goal is
/// never replaced. `--once` (automatic arming) also refuses an ended or
/// unreadable record, so a resumed session never re-arms a goal that expired,
/// hit its cap, or was met or cleared. The owner's plain `arm` may start a new
/// goal after one ended, and may overwrite a record nothing can read, which
/// the hook already treats as no goal.
fn check_arm(directory: &Path, session: &str, path: &Path, once: bool) {
    let record = read_record(path);
    match &record {
        Record::Absent => return,
        Record::Ended { .. } | Record::Unreadable if !once => return,
        Record::Active(_) => {
            eprintln!("{}", record.status(session));
            eprintln!("If the owner asked to replace it, run `claude-goal clear REASON` first.");
        }
        _ => eprintln!("{}\n--once never arms a session that already had a goal.", record.status(session)),
    }
    log(directory, session, "refused", json!({}));
    exit(3)
}

/// Under the lock: end an active goal whose deadline has passed, exactly as
/// the Stop hook would. A session can idle past its deadline with no Stop in
/// between, and the owner's next goal must not be refused by a dead one.
fn expire_if_due(directory: &Path, session: &str, path: &Path) {
    if let Some(goal) = read_goal(path).filter(|goal| now() >= goal.deadline) {
        if end_goal(path, "expired").is_ok() {
            log(directory, session, "expired", json!({"continuations": goal.continuations}));
        }
    }
}

fn locked(directory: &Path) -> File {
    lock(directory, CLI_LOCK_WAIT)
        .unwrap_or_else(|| fail("the goal state is locked by another claude-goal command; try again"))
}

fn cli(arguments: &[String]) {
    let directory = state_directory().unwrap_or_else(|| fail("no state directory (HOME unset)"));
    let session = std::env::var("CLAUDE_CODE_SESSION_ID").unwrap_or_default();
    let path = goal_path(&directory, &session)
        .unwrap_or_else(|| fail("run this from a Claude Code session (CLAUDE_CODE_SESSION_ID unset or invalid)"));
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments.as_slice() {
        ["arm", rest @ ..] => {
            let (once, hours) = match rest {
                [] => (false, None),
                ["--once"] => (true, None),
                ["--hours", value] => (false, Some(value)),
                ["--once", "--hours", value] | ["--hours", value, "--once"] => (true, Some(value)),
                _ => fail("usage: claude-goal arm [--once] [--hours N] < condition"),
            };
            let hours = match hours {
                None => DEFAULT_HOURS,
                Some(value) => value
                    .parse::<f64>()
                    .ok()
                    .filter(|h| *h > 0.0 && *h <= MAX_HOURS)
                    .unwrap_or_else(|| fail(&format!("--hours must be above 0 and at most {MAX_HOURS}"))),
            };
            // Read stdin before taking the lock, so a slow writer never holds it.
            let mut condition = String::new();
            let _ = std::io::stdin().read_to_string(&mut condition);
            let condition = condition.trim().to_string();
            let lock = locked(&directory);
            expire_if_due(&directory, &session, &path);
            check_arm(&directory, &session, &path, once);
            if condition.is_empty() || condition.chars().count() > MAX_CONDITION {
                fail(&format!("the condition (on stdin) must be 1-{MAX_CONDITION} characters"));
            }
            let armed = now();
            let goal = Goal { condition, armed, deadline: armed + hours * 3600.0, continuations: 0 };
            write_atomically(&path, &goal).unwrap_or_else(|e| fail(&format!("cannot save the goal: {e}")));
            log(&directory, &session, "armed", json!({"hours": hours, "once": once}));
            drop(lock);
            println!(
                "Goal armed for session {session} until {} (at most {MAX_CONTINUATIONS} forced continuations):\n{}",
                utc(goal.deadline),
                goal.condition
            );
        }
        [] | ["status"] => {
            // Only a session with a goal takes the lock; a busy lock still
            // reports, without reconciling.
            if read_goal(&path).is_some() {
                if let Some(_lock) = lock(&directory, CLI_LOCK_WAIT) {
                    expire_if_due(&directory, &session, &path);
                }
            }
            println!("{}", read_record(&path).status(&session));
        }
        [command @ ("met" | "clear"), note] if !note.trim().is_empty() => {
            let lock = locked(&directory);
            expire_if_due(&directory, &session, &path);
            read_goal(&path).unwrap_or_else(|| fail(&format!("no goal armed for session {session}")));
            end_goal(&path, command).unwrap_or_else(|e| fail(&format!("cannot disarm: {e}")));
            // The note (evidence or reason) goes to the session only: neither
            // the tombstone nor the log keeps it.
            log(&directory, &session, command, json!({}));
            drop(lock);
            println!("Goal {}: {}", if *command == "met" { "met" } else { "cleared" }, note.trim());
        }
        _ => fail("usage: claude-goal [status | arm [--once] [--hours N] < condition | met EVIDENCE | clear REASON]"),
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let handler: Option<fn() -> Option<String>> = match arguments.as_slice() {
        [command] if command == "hook" => Some(hook),
        [command] if command == "delegation" => Some(delegation),
        _ => None,
    };
    if let Some(handler) = handler {
        // Fail open: a panic or any error lets the session stop, or the call run.
        std::panic::set_hook(Box::new(|_| {}));
        if let Ok(Some(line)) = std::panic::catch_unwind(handler) {
            println!("{line}");
        }
        exit(0);
    }
    cli(&arguments);
}
