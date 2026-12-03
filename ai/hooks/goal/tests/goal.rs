//! Blocking rules of the session goal, run against the built binary. A goal
//! that blocks a session it was not armed for, blocks forever, busy-waits a
//! session that has a wake scheduled, or blocks without a saved count would
//! bring back the 2026-10-31 Stop loop.

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_claude-goal");
const SESSION: &str = "0d9f6c2e-goal-test";

fn state() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "claude-goal-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(state: &Path, args: &[&str], stdin: &str, session: &str) -> Output {
    let mut child = Command::new(BIN)
        .args(args)
        .env_clear()
        .env("XDG_STATE_HOME", state)
        .env("CLAUDE_CODE_SESSION_ID", session)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn stop_with(state: &Path, session: &str, extra: Value) -> String {
    let mut event = json!({"hook_event_name": "Stop", "session_id": session, "cwd": "/",
                           "stop_hook_active": false, "background_tasks": [], "session_crons": []});
    event.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let output = run(state, &["hook"], &event.to_string(), "");
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn stop(state: &Path) -> String {
    stop_with(state, SESSION, json!({}))
}

fn goal_file(state: &Path) -> PathBuf {
    state.join("claude-goals").join(format!("{SESSION}.json"))
}

fn count(state: &Path) -> i64 {
    serde_json::from_str::<Value>(&fs::read_to_string(goal_file(state)).unwrap()).unwrap()["continuations"]
        .as_i64()
        .unwrap()
}

fn edit(state: &Path, field: &str, value: Value) {
    let mut goal: Value = serde_json::from_str(&fs::read_to_string(goal_file(state)).unwrap()).unwrap();
    goal[field] = value;
    fs::write(goal_file(state), goal.to_string()).unwrap();
}

fn armed(condition: &str) -> PathBuf {
    let state = state();
    assert!(run(&state, &["arm"], condition, SESSION).status.success());
    state
}

#[test]
fn no_goal_lets_the_session_stop() {
    assert_eq!(stop(&state()), "");
}

#[test]
fn armed_goal_blocks_only_its_own_session_and_counts() {
    let state = armed("PR 12 is merged with green checks");
    let decision: Value = serde_json::from_str(&stop(&state)).unwrap();
    assert_eq!(decision.as_object().unwrap().len(), 2);
    assert_eq!(decision["decision"], "block");
    assert!(decision["reason"].as_str().unwrap().contains("PR 12 is merged"));
    assert_eq!(count(&state), 1);
    assert_eq!(stop_with(&state, "another-session", json!({})), "");
    assert_eq!(stop_with(&state, "../claude-goals/x", json!({})), "");
}

#[test]
fn a_pending_wake_lets_the_session_idle_uncounted() {
    let state = armed("x");
    for key in ["session_crons", "background_tasks"] {
        assert_eq!(stop_with(&state, SESSION, json!({key: [{"id": "wake"}]})), "", "{key}");
    }
    assert_eq!(count(&state), 0);
}

#[test]
fn deadline_and_cap_disarm() {
    let state = armed("x");
    edit(&state, "deadline", json!(1.0));
    assert_eq!(stop(&state), "");
    assert!(!goal_file(&state).exists());

    let state = armed("x");
    edit(&state, "continuations", json!(200));
    assert_eq!(stop(&state), "");
    assert!(!goal_file(&state).exists());
}

#[test]
fn an_unreadable_goal_lets_the_session_stop() {
    let state = armed("x");
    edit(&state, "condition", json!(""));
    assert_eq!(stop(&state), "");
}

#[test]
fn a_count_that_cannot_be_saved_is_never_sent() {
    if unsafe_root() {
        return;
    }
    let state = armed("x");
    let directory = goal_file(&state).parent().unwrap().to_path_buf();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o500)).unwrap();
    let output = stop(&state);
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(output, "");
}

fn unsafe_root() -> bool {
    // Permission bits do not stop root; the case cannot be observed there.
    Command::new("id").arg("-u").output().map(|o| o.stdout == b"0\n").unwrap_or(false)
}

/// Bytes of `line` once re-encoded the way the supervisor forwards it: Python's
/// `json.dumps` writes every non-ASCII character as `\uXXXX`, a surrogate pair
/// above U+FFFF. The supervisor drops anything over one pipe write (512).
fn forwarded_len(line: &str) -> usize {
    line.trim_end().chars().map(|c| if c.is_ascii() { 1 } else { 6 * c.len_utf16() }).sum()
}

#[test]
fn a_long_non_ascii_condition_still_fits_one_pipe_write_as_forwarded() {
    for condition in ["ü".repeat(3000), "PR 12 merged — “green” → 😀 ".repeat(40)] {
        let state = armed(&condition);
        let output = stop(&state);
        assert!(forwarded_len(&output) <= 512, "{}", forwarded_len(&output));
        assert_eq!(serde_json::from_str::<Value>(&output).unwrap()["decision"], "block");
    }
}

#[test]
fn cli_status_met_clear_and_log() {
    let state = armed("PR 12 is merged");
    stop(&state);
    let status = String::from_utf8(run(&state, &["status"], "", SESSION).stdout).unwrap();
    assert!(status.contains("PR 12 is merged") && status.contains("1/200"), "{status}");
    assert!(run(&state, &["met", "gh pr view 12: MERGED"], "", SESSION).status.success());
    assert!(!goal_file(&state).exists());
    assert_eq!(stop(&state), "");
    let log = fs::read_to_string(state.join("claude-goals/log.jsonl")).unwrap();
    let events: Vec<String> = log
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap()["event"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(events, ["armed", "continued", "met"]);
    assert!(!run(&state, &["clear", "nothing"], "", SESSION).status.success());
    assert!(!run(&state, &["arm"], "  ", SESSION).status.success());
    assert!(!run(&state, &["arm", "--hours", "1000"], "x", SESSION).status.success());
    assert!(!run(&state, &["status"], "", "").status.success());
}

/// 2026-12-03: a session called branches "ready" while its only running shell
/// was a merge queue that had merged none of them. A running task the final
/// message does not disclose by id blocks the stop; a line naming it with its
/// waiting state lets the turn end. A false "finished" still blocks, and
/// Claude Code's own ambient monitor never does.
#[test]
fn a_running_task_the_final_message_does_not_name_blocks_the_stop() {
    let state = state();
    let tasks = json!([{"id": "bp1522eyx", "type": "shell", "status": "running",
                        "description": "Ship #1519 and the flattened branches"}]);
    let output = stop_with(&state, SESSION, json!({"background_tasks": tasks,
                                                    "last_assistant_message": "web-lib-2 is ready to ship."}));
    let decision: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(decision["decision"], "block");
    let reason = decision["reason"].as_str().unwrap();
    assert!(reason.contains("bp1522eyx (Ship #1519 and the flattened branches)"), "{reason}");
    let finished = "bp1522eyx finished; web-lib-2 is ready.";
    let output = stop_with(&state, SESSION, json!({"background_tasks": tasks, "last_assistant_message": finished}));
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap()["decision"], "block");
    for false_claim in ["bp1522eyx finished; ready.", "The queue (`bp1522eyx`) is no longer running; ready."] {
        let output = stop_with(&state, SESSION, json!({"background_tasks": tasks, "last_assistant_message": false_claim}));
        assert_eq!(serde_json::from_str::<Value>(&output).unwrap()["decision"], "block", "{false_claim}");
    }
    let named = "Merged: #1519.\n- `bp1522eyx`: waiting on #1519's CI since 09:43, the merge queue.";
    assert_eq!(stop_with(&state, SESSION, json!({"background_tasks": tasks, "last_assistant_message": named})), "");
    assert_eq!(stop_with(&state, SESSION, json!({"last_assistant_message": "done"})), "");
    let ambient = json!([{"id": "m1", "type": "monitor", "status": "running", "description": "artifact presence"}]);
    assert_eq!(stop_with(&state, SESSION, json!({"background_tasks": ambient, "last_assistant_message": "done"})), "");
    let watch = json!([{"id": "m2", "type": "monitor", "status": "running", "command": "gh run watch 1"}]);
    let output = stop_with(&state, SESSION, json!({"background_tasks": watch, "last_assistant_message": "done"}));
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap()["decision"], "block");
}

#[test]
fn many_unnamed_tasks_still_fit_one_pipe_write_as_forwarded() {
    let state = state();
    let tasks: Vec<Value> = (0..40)
        .map(|n| json!({"id": format!("task{n:04}"), "type": "shell", "description": "Läuft — “warten” → 😀 ".repeat(20)}))
        .collect();
    let output = stop_with(&state, SESSION, json!({"background_tasks": tasks, "last_assistant_message": ""}));
    assert!(forwarded_len(&output) <= 512, "{}", forwarded_len(&output));
    let reason = serde_json::from_str::<Value>(&output).unwrap()["reason"].as_str().unwrap().to_string();
    assert!(reason.contains("task0000") && reason.contains("more"), "{reason}");
}

#[test]
fn an_expired_goal_is_disarmed_even_when_a_running_shell_blocks() {
    let state = armed("x");
    edit(&state, "deadline", json!(0.0));
    let tasks = json!([{"id": "b1", "type": "shell", "status": "running"}]);
    let output = stop_with(&state, SESSION, json!({"background_tasks": tasks, "last_assistant_message": ""}));
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap()["decision"], "block");
    assert!(!goal_file(&state).exists());
}
