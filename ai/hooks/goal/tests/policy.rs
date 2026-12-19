//! The owner's rules, run against the built binary with transcripts in Claude
//! Code's JSONL shape. Each test protects one rule from a real repeat
//! (src/policy.rs): blocking what the owner corrected, and letting through
//! what they did not.

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_claude-goal");

fn scratch() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "claude-policy-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(args: &[&str], input: &Value, state: &PathBuf) -> String {
    let mut child = Command::new(BIN)
        .args(args)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("XDG_STATE_HOME", state)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn owner(text: &str) -> Value {
    json!({"type": "user", "message": {"role": "user", "content": text}})
}

fn tool(name: &str, input: Value) -> Value {
    tool_id(name, "toolu_1", input)
}

fn tool_id(name: &str, id: &str, input: Value) -> Value {
    json!({"type": "assistant", "message": {"role": "assistant",
           "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
}

fn result() -> Value {
    json!({"type": "user", "message": {"role": "user",
           "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}]}})
}

fn transcript(dir: &PathBuf, entries: &[Value]) -> String {
    let path = dir.join("transcript.jsonl");
    let body: Vec<String> = entries.iter().map(Value::to_string).collect();
    fs::write(&path, body.join("\n") + "\n").unwrap();
    path.to_string_lossy().into_owned()
}

fn stop(message: &str, transcript: Option<&str>, active: bool) -> String {
    let dir = scratch();
    let mut event = json!({"hook_event_name": "Stop", "session_id": "policy-test", "cwd": "/",
                           "stop_hook_active": active, "background_tasks": [], "session_crons": [],
                           "last_assistant_message": message});
    if let Some(path) = transcript {
        event["transcript_path"] = json!(path);
    }
    run(&["hook"], &event, &dir)
}

fn blocked_with(output: &str, words: &str) -> bool {
    if output.is_empty() {
        return false;
    }
    let value: Value = serde_json::from_str(output.trim()).unwrap();
    value["decision"] == "block" && value["reason"].as_str().unwrap().contains(words)
}

/// A local repository with a single base commit.
fn fixture(dir: &Path, branch: &str) -> impl Fn(&[&str]) -> String {
    fs::create_dir_all(dir).unwrap();
    let git = fixture_in(dir);
    git(&["init", "-b", branch]);
    fs::write(dir.join("README"), "base\n").unwrap();
    git(&["add", "README"]);
    git(&["commit", "-m", "base"]);
    git
}

/// Git in an existing directory, with a fixed identity.
fn fixture_in(dir: &Path) -> impl Fn(&[&str]) -> String {
    let root = dir.to_path_buf();
    move |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(&root)
            .args(["-c", "user.name=Fixture", "-c", "user.email=test@example.invalid"])
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {}", String::from_utf8_lossy(&result.stderr));
        String::from_utf8(result.stdout).unwrap()
    }
}

/// A file the owner or another session left dirty an hour before this
/// session began.
fn aged(path: &Path) {
    fs::write(path, "someone else's\n").unwrap();
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options().write(true).open(path).unwrap().set_modified(hour_ago).unwrap();
}

fn pre_tool(state: &PathBuf, cwd: &Path, client: &str, input: Value) {
    let event = json!({"hook_event_name": "PreToolUse", "session_id": "policy-test",
                       "cwd": cwd, "tool_name": "Bash", "tool_input": input});
    let args: &[&str] = if client == "codex" { &["hook", "codex"] } else { &["hook"] };
    assert_eq!(run(args, &event, state), "");
}

fn shell_result(output: &str, failed: bool) -> Value {
    let mut done = result();
    done["message"]["content"][0]["content"] = json!(output);
    done["message"]["content"][0]["is_error"] = json!(failed);
    done
}

fn stop_in(state: &PathBuf, cwd: &Path, client: &str, active: bool, message: &str) -> String {
    let event = json!({"hook_event_name": "Stop", "session_id": "policy-test", "cwd": cwd,
                       "stop_hook_active": active, "last_assistant_message": message,
                       "transcript_path": state.join("transcript.jsonl")});
    run(if client == "codex" { &["hook", "codex"] } else { &["hook"] }, &event, state)
}

/// #444 blocked once, so a session could simply stop again; and it blocked a
/// reviewer for the commits of the session whose checkout it shared.
#[test]
fn unpushed_commits_block_every_stop_when_the_session_made_them() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "topic");
    let stop_here = |active, message| stop_in(&state, &repo, "claude", active, message);
    fs::write(repo.join("README"), "local\n").unwrap();
    let commit = git(&["commit", "-am", "local"]);
    transcript(&state, &[owner("Fix it."), tool("Bash", json!({"command": "git commit -m local"})), shell_result(&commit, false)]);
    assert!(blocked_with(&stop_here(false, "Done."), "1 unpushed commit"), "no remote contains the commit");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD~1"]);
    let output = stop_here(false, "Done.");
    for detail in [
        "widget", "topic", "1 unpushed commit", "could not reach the remote", "never directly to main", "stays blocked",
    ] {
        assert!(blocked_with(&output, detail), "{output}");
    }
    assert!(blocked_with(&stop_here(true, "Done."), "1 unpushed commit"), "stopping again must not escape");
    assert!(blocked_with(&stop_here(true, "Blocked: the remote refuses the key."), "1 unpushed commit"), "no escape line");
    transcript(&state, &[owner("Review the diff and report findings.")]);
    assert_eq!(stop_here(false, "Done."), "", "another session's commit in a shared checkout");
    transcript(&state, &[owner("Independent read-only review."), tool("Bash", json!({"command": "git commit -m x"})), shell_result(&commit, false)]);
    assert!(blocked_with(&stop_here(false, "Done."), "1 unpushed commit"), "a read-only label does not excuse a commit");
    transcript(&state, &[owner("Fix it."), tool("Bash", json!({"command": "git -C . commit -m local"})), shell_result(&commit, false)]);
    git(&["switch", "--detach"]);
    assert!(blocked_with(&stop_here(false, "Done."), "1 unpushed commit"));
    git(&["update-ref", "refs/remotes/origin/other", "HEAD"]);
    assert_eq!(stop_here(false, "Done."), "", "already on another origin branch");
}

/// A squash merge leaves the original commits only under refs/pull after
/// the source branch is deleted and the remote-tracking branch is pruned.
#[test]
fn pr_head_covers_the_pruned_branch_but_not_a_later_local_commit() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    let bare = state.join("remote.git");
    git(&["init", "--bare", bare.to_str().unwrap()]);
    let remote = fixture_in(&bare);
    git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&["push", "origin", "main"]);
    git(&["switch", "-c", "topic"]);
    fs::write(repo.join("README"), "first\n").unwrap();
    let first = git(&["commit", "-am", "first"]);
    fs::write(repo.join("README"), "second\n").unwrap();
    let second = git(&["commit", "-am", "second"]);
    git(&["push", "origin", "topic"]);
    remote(&["update-ref", "refs/pull/1/head", "refs/heads/topic"]);
    // An unrelated PR that was never fetched must not invalidate this one.
    let other = remote(&["commit-tree", "refs/heads/main^{tree}", "-m", "remote only"]);
    remote(&["update-ref", "refs/pull/2/head", other.trim()]);
    remote(&["update-ref", "-d", "refs/heads/topic"]);
    git(&["fetch", "--prune", "origin"]);
    assert_eq!(git(&["for-each-ref", "--contains", "HEAD~1", "refs/remotes"]), "");

    let stop = || stop_in(&state, &repo, "claude", false, "Done.");
    transcript(&state, &[
        tool("Bash", json!({"command": "git commit -am first && git commit -am second"})),
        shell_result(&format!("{first}{second}"), false),
    ]);
    assert_eq!(stop(), "", "both the PR head and its ancestor were published");

    transcript(&state, &[tool("Bash", json!({"command": "git switch -c topic"})), result()]);
    assert_eq!(stop(), "", "the session-created branch was published too");
    fs::write(repo.join("README"), "never pushed\n").unwrap();
    git(&["commit", "-am", "local"]);
    assert!(blocked_with(&stop(), "1 unpushed commit"), "the PR cannot cover a later commit");
}

/// Matching file contents on main cannot show that a particular commit was
/// pushed. A failed compound command can print the SHA before it fails.
#[test]
fn failed_push_then_switch_still_checks_the_exact_commit() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&["switch", "-c", "topic"]);
    fs::write(repo.join("README"), "changed\n").unwrap();
    let commit = git(&["commit", "-am", "change"]);
    git(&["switch", "main"]);
    transcript(&state, &[
        tool("Bash", json!({"command": "cd widget && env -C . git commit -am change && git push"})),
        shell_result(&format!("{commit}\nfatal: push failed"), true),
        tool_id("Bash", "back", json!({"command": "git -C widget switch main"})),
    ]);
    let stop = || stop_in(&state, &state, "claude", true, "Done.");
    assert!(blocked_with(&stop(), "1 unpushed commit"));
    fs::write(repo.join("README"), "changed\n").unwrap();
    git(&["commit", "-am", "independent change"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    assert!(blocked_with(&stop(), "1 unpushed commit"));
    git(&["remote", "add", "backup", "missing"]);
    git(&["update-ref", "refs/remotes/backup/published", "topic"]);
    assert_eq!(stop(), "", "another remote contains it");
}

#[test]
fn codex_uses_commit_output_even_when_head_has_moved() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&["switch", "-c", "topic"]);
    fs::write(repo.join("README"), "mine\n").unwrap();
    let output = git(&["commit", "-am", "change"]);
    git(&["switch", "main"]);
    let command = |cmd: &str| codex_item(json!({"type": "CommandExecution", "status": "failed",
        "command": cmd, "cwd": repo, "aggregated_output": output}));
    transcript(&state, &[command("git commit -am change && git push")]);
    assert!(blocked_with(&stop_in(&state, &state, "codex", true, "Done."), "1 unpushed commit"));
    transcript(&state, &[command("cat log")]);
    assert_eq!(stop_in(&state, &state, "codex", true, "Done."), "", "quoted output");
}

#[test]
fn earlier_edit_does_not_claim_another_sessions_commit() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    fs::write(repo.join("README"), "theirs\n").unwrap();
    git(&["commit", "-am", "theirs"]);
    transcript(&state, &[tool("Edit", json!({"file_path": repo.join("README")})), result()]);
    assert_eq!(stop_in(&state, &repo, "claude", false, "Done."), "");
}

#[test]
fn a_created_branch_stays_in_scope_after_switching_back() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&["switch", "-c", "topic"]);
    fs::write(repo.join("README"), "new\n").unwrap();
    git(&["commit", "-qam", "quiet"]);
    git(&["switch", "main"]);
    for command in ["git switch -c topic", "git checkout -b topic"] {
        transcript(&state, &[codex_item(json!({"type": "CommandExecution", "status": "completed",
            "command": command, "cwd": repo, "aggregated_output": ""}))]);
        assert!(blocked_with(&stop_in(&state, &state, "codex", true, "Done."), "1 unpushed commit"));
    }
    git(&["update-ref", "refs/remotes/origin/topic", "topic"]);
    assert_eq!(stop_in(&state, &state, "codex", true, "Done."), "");
}

/// Dirty worktrees were 258 of the audit's items and #444 never looked at
/// them; a file another session or the owner left there is not this one's.
#[test]
fn uncommitted_files_from_this_session_block_and_older_ones_do_not() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "topic");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    aged(&repo.join("theirs.txt"));
    let wrote = |name: &str| tool("Write", json!({"file_path": repo.join(name), "content": "x"}));
    transcript(&state, &[owner("Fix it."), wrote("ignored.txt"), result()]);
    assert_eq!(stop_in(&state, &repo, "claude", false, "Done."), "", "only another session's file is dirty");
    fs::write(repo.join("mine.txt"), "mine\n").unwrap();
    fs::write(repo.join("README"), "edited\n").unwrap();
    transcript(&state, &[owner("Fix it."), wrote("mine.txt"), result(), tool("Edit", json!({"file_path": repo.join("README")})), result()]);
    let output = stop_in(&state, &repo, "claude", false, "Done.");
    assert!(blocked_with(&output, "widget (topic): 2 uncommitted files"), "{output}");
    git(&["add", "mine.txt", "README"]);
    git(&["commit", "-m", "mine"]);
    git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    assert_eq!(stop_in(&state, &repo, "claude", false, "Done."), "", "committed and pushed");
}

/// Claude `Agent` worktrees under `<repo>/.claude/worktrees/` held about 100
/// dirty items in one repository: the parent only ever checked its own cwd.
#[test]
fn a_sub_agent_worktree_the_session_created_must_be_pushed() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let agent = repo.join(".claude/worktrees/agent-a1");
    let other = repo.join(".claude/worktrees/agent-b2");
    git(&["worktree", "add", "-b", "worktree-agent-a1", agent.to_str().unwrap()]);
    git(&["worktree", "add", "-b", "worktree-agent-b2", other.to_str().unwrap()]);
    fs::write(agent.join("new.txt"), "agent work\n").unwrap();
    fs::write(other.join("new.txt"), "another session's agent\n").unwrap();
    let finished = json!({"type": "user", "toolUseResult": {"status": "completed", "worktreePath": agent,
                          "worktreeBranch": "worktree-agent-a1"},
                          "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "done"}]}});
    // agent-c3 ran in the background: only its completion notification names
    // its worktree. agent-b2 is another session's, quoted in a tool's output.
    let background = repo.join(".claude/worktrees/agent-c3");
    git(&["worktree", "add", "-b", "worktree-agent-c3", background.to_str().unwrap()]);
    fs::write(background.join("new.txt"), "background agent work\n").unwrap();
    let notified = json!({"type": "queue-operation", "operation": "enqueue", "timestamp": "2026-12-19T10:00:00.000Z",
                          "content": format!("<task-notification>\n<tool-use-id>toolu_2</tool-use-id>\n<worktree><worktreePath>{}</worktreePath>\
                                              <worktreeBranch>worktree-agent-c3</worktreeBranch></worktree>\n</task-notification>", background.display())});
    let quoted = json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_3",
                        "content": format!("<task-notification><worktreePath>{}</worktreePath></task-notification>", other.display())}]}});
    transcript(&state, &[owner("Fix it."), tool("Agent", json!({"isolation": "worktree"})), finished, notified, quoted]);
    let output = stop_in(&state, &repo, "claude", false, "Done.");
    assert!(blocked_with(&output, "worktree you created agent-a1 (worktree-agent-a1): 1 uncommitted file;"), "{output}");
    assert!(blocked_with(&output, "worktree you created agent-c3 (worktree-agent-c3): 1 uncommitted file."), "{output}");
    assert!(!output.contains("agent-b2"), "{output}");
}

#[test]
fn shell_edits_compare_to_first_contact_even_on_initially_dirty_paths() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    fs::write(repo.join("README"), "old\n").unwrap();
    fs::write(repo.join("unchanged"), "theirs\n").unwrap();
    let input = json!({"command": "git -C widget status && cd widget && sed -i '' s/old/new/ README"});
    pre_tool(&state, &state, "claude", input.clone());
    fs::write(repo.join("README"), "new\n").unwrap();
    pre_tool(&state, &repo, "claude", json!({"command": "git status"}));
    transcript(&state, &[tool("Bash", input), result()]);
    let stop = || stop_in(&state, &state, "claude", true, "Done.");
    assert!(blocked_with(&stop(), "widget (main): 1 uncommitted file."));
    fs::write(repo.join("README"), "old\n").unwrap();
    assert_eq!(stop(), "", "identical content despite rewritten timestamps");
    // A staged edit can leave the working copy identical to first contact.
    fs::write(repo.join("README"), "index only\n").unwrap();
    git(&["add", "README"]);
    fs::write(repo.join("README"), "old\n").unwrap();
    assert!(blocked_with(&stop(), "1 uncommitted file"), "the staged blob changed");
    git(&["rm", "-f", "README"]);
    assert!(blocked_with(&stop(), "1 uncommitted file"), "a staged deletion");
}

#[test]
fn formatter_in_a_codex_workdir_outside_the_session_cwd() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    pre_tool(&state, &state, "codex", json!({"command": "nix fmt", "workdir": repo}));
    fs::write(repo.join("README"), "formatted\n").unwrap();
    transcript(&state, &[]);
    assert!(blocked_with(&stop_in(&state, &state, "codex", false, "Done."), "1 uncommitted file"),
            "the formatter has changed the file but has not returned yet");
    transcript(&state, &[codex_item(json!({"type": "CommandExecution", "status": "completed",
        "cwd": format!("file://{}", repo.display()), "command": ["/bin/zsh", "-lc", "nix fmt"]}))]);
    assert!(blocked_with(&stop_in(&state, &state, "codex", false, "Done."), "widget (main): 1 uncommitted file"));
}

#[test]
fn created_worktree_branch_is_checked_even_after_removing_the_worktree() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let worktree = state.join("widget-fix");
    git(&["worktree", "add", "-b", "fix", worktree.to_str().unwrap()]);
    fs::write(worktree.join("README"), "fixed\n").unwrap();
    fixture_in(&worktree)(&["commit", "-am", "fix"]);
    let add = tool("Bash", json!({"command": "git worktree add -b fix ../widget-fix"}));
    let stop = || stop_in(&state, &repo, "claude", false, "Done.");
    // A failed attempt to create an existing checkout does not own it.
    let failed = Command::new("git").current_dir(&repo)
        .args(["worktree", "add", "-b", "fix", "../widget-fix"]).output().unwrap();
    assert!(!failed.status.success());
    transcript(&state, &[add.clone(), shell_result(&String::from_utf8_lossy(&failed.stderr), true)]);
    assert_eq!(stop(), "", "the existing worktree belongs to someone else");
    transcript(&state, &[add, result()]);
    assert!(blocked_with(&stop(), "worktree you created widget-fix (fix): 1 unpushed commit"));
    git(&["worktree", "remove", worktree.to_str().unwrap()]);
    assert!(blocked_with(&stop(), "1 unpushed commit"));
}

#[test]
fn dirty_thirteenth_worktree_is_not_dropped() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let mut entries = Vec::new();
    for i in 1..=13 {
        let path = state.join(format!("tree-{i:02}"));
        git(&["worktree", "add", "--detach", path.to_str().unwrap()]);
        entries.push(tool_id("Bash", &format!("tree-{i}"), json!({
            "command": format!("git worktree add --detach ../tree-{i:02}")
        })));
        let mut done = result();
        done["message"]["content"][0]["tool_use_id"] = json!(format!("tree-{i}"));
        entries.push(done);
        if i == 13 {
            fs::write(path.join("new.txt"), "mine\n").unwrap();
        }
    }
    transcript(&state, &entries);
    assert!(blocked_with(&stop_in(&state, &repo, "claude", false, "Done."), "tree-13"));
}

#[test]
fn pending_wakeups_never_excuse_local_work() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "main");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    fs::write(repo.join("mine"), "mine\n").unwrap();
    let path = transcript(&state, &[tool("Write", json!({"file_path": repo.join("mine")})), result()]);
    let mut event = json!({"hook_event_name": "Stop", "session_id": "policy-test", "cwd": repo,
                           "transcript_path": path, "last_assistant_message": "b1: running", "stop_hook_active": true});
    for key in ["session_crons", "background_tasks"] {
        event[key] = json!([{"type": "shell", "id": "b1"}]);
        let output = run(&["hook"], &event, &state);
        assert!(blocked_with(&output, "1 uncommitted file"), "{key}: {output}");
        event[key] = json!([]);
    }
}

fn codex_item(item: Value) -> Value {
    json!({"type": "event_msg", "payload": {"type": "item_completed", "turn_id": "t", "item": item}})
}

/// Codex had no Stop hook: at 09:37 UTC on 2026-12-19, after #444, a Codex
/// thread ended "The commit remains local."
#[test]
fn codex_stops_are_held_to_the_same_rule() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo, "topic");
    git(&["remote", "add", "origin", "missing"]);
    git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    fs::write(repo.join("mine.txt"), "mine\n").unwrap();
    let prompt = |text: &str| codex_item(json!({"type": "UserMessage", "content": [{"type": "text", "text": text}]}));
    let changed = codex_item(json!({"type": "FileChange", "status": "completed",
                                    "changes": {repo.join("mine.txt").to_str().unwrap(): {"type": "add", "content": "mine\n"}}}));
    transcript(&state, &[prompt("Implement it."), changed.clone()]);
    let output = stop_in(&state, &repo, "codex", true, "The commit remains local.");
    assert!(blocked_with(&output, "1 uncommitted file"), "{output}");
    git(&["add", "mine.txt"]);
    let commit = git(&["commit", "-m", "local"]);
    let committed = codex_item(json!({"type": "CommandExecution", "status": "completed", "exit_code": 0,
                                      "cwd": format!("file://{}", repo.display()),
                                      "aggregated_output": commit, "command": ["/bin/zsh", "-lc", "git commit -m local"]}));
    transcript(&state, &[prompt("Implement it."), committed]);
    assert!(blocked_with(&stop_in(&state, &repo, "codex", false, "Done."), "1 unpushed commit"));
    git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    pre_tool(&state, &repo, "codex", json!({"command": "git diff"}));
    fs::write(repo.join("theirs.txt"), "another session's\n").unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let looked = json!({"type": "event_msg", "payload": {"type": "item_completed", "turn_id": "t",
                        "started_at_ms": now - 1000, "completed_at_ms": now + 1000,
                        "item": {"type": "CommandExecution", "status": "completed", "exit_code": 0,
                                 "cwd": format!("file://{}", repo.display()), "command": ["/bin/zsh", "-lc", "git diff"]}}});
    transcript(&state, &[prompt("Read-only review: do not edit files."), looked.clone()]);
    assert_eq!(stop_in(&state, &repo, "codex", false, "Done."), "", "a read-only turn that changed nothing");
    transcript(&state, &[prompt("Implement it."), looked]);
    assert_eq!(stop_in(&state, &repo, "codex", false, "Done."), "", "git diff did not write their file");
    fs::remove_file(repo.join("theirs.txt")).unwrap();

    // apply_patch moved a file, keyed by its old path; once staged, status
    // lists the rename under the new path.
    git(&["mv", "mine.txt", "moved.txt"]);
    let moved = codex_item(json!({"type": "FileChange", "status": "completed", "changes": {repo.join("mine.txt").to_str().unwrap():
                                  {"type": "update", "move_path": repo.join("moved.txt"), "unified_diff": ""}}}));
    transcript(&state, &[prompt("Implement it."), moved]);
    let output = stop_in(&state, &repo, "codex", false, "Done.");
    assert!(blocked_with(&output, "1 uncommitted file"), "a staged move: {output}");
}

#[test]
fn an_offer_or_question_at_the_end_blocks_once() {
    for message in [
        "Found it: the action was never added. Want me to add it?",
        "The deploy step is missing from the gate. Should I wire it in?",
        "Done with the audit. If you want, I can also open a PR for the two fixes.",
        "Two options: A or B. Let me know which you prefer.",
        // Real endings: work deferred to the owner's say-so, a decision handed back.
        "Four items remain.\n\nThese runs never tested a click right after load. Unless you redirect me, I'll start on item 1.",
        "All merged.\n\n**Your decision:** whether to adopt the platform. I recommended no.",
    ] {
        assert!(blocked_with(&stop(message, None, false), "act, then report"), "{message}");
        // A Stop block already being answered is never blocked again.
        assert_eq!(stop(message, None, true), "", "{message}");
    }
}

#[test]
fn a_blocker_stated_as_fact_or_an_instruction_is_not_an_offer() {
    for message in [
        "Everything is merged and deployed.\n\nBlocked: the last step needs the SMS code sent to your phone. Should I wait?",
        "The new design is live. Refresh the tab with Cmd-Shift-R if you want to see it now.",
        "Fixed and deployed; the production check passed.",
    ] {
        assert_eq!(stop(message, None, false), "", "{message}");
    }
    // A question quoted earlier in the report is not how the turn ends.
    let quoted = "You asked: should I buy the bigger machine? I measured both. The small one is enough. It is deployed.";
    assert_eq!(stop(quoted, None, false), "");
}

#[test]
fn a_recommendation_from_a_turn_that_changed_nothing_blocks() {
    let dir = scratch();
    let read_only_turn = transcript(
        &dir,
        &[owner("Why does merging not deploy? Isn't that normal practice?"),
          tool("Read", json!({"file_path": "/repo/.github/workflows/gate.yml"})),
          result()],
    );
    let message = "Nothing triggers the release after a merge. My recommendation is to automate deployments.";
    assert!(blocked_with(&stop(message, Some(&read_only_turn), false), "finish the work"));
    // A workaround in place of the missing feature is the same failure.
    let workaround = "You can pick Overview and set its initial view instead. But there should be a standalone \
                      item. That was never implemented. I haven't changed your layout.";
    assert!(blocked_with(&stop(workaround, Some(&read_only_turn), false), "finish the work"));
    assert_eq!(stop(message, Some(&read_only_turn), true), "");
    let declined = format!("{message}\n\nNo action: you asked only how it works.");
    assert_eq!(stop(&declined, Some(&read_only_turn), false), "");
    // Status lines are not proposals (real turn endings said these mid-work).
    assert_eq!(stop("The fix is committed; lint is next.", Some(&read_only_turn), false), "");
    assert_eq!(stop("The test database should be starting now.", Some(&read_only_turn), false), "");
    // Work still running wakes the session, so its progress report may stop.
    let dir = scratch();
    let event = json!({"hook_event_name": "Stop", "session_id": "policy-test", "cwd": "/", "stop_hook_active": false,
                       "background_tasks": [{"id": "b1", "type": "shell", "description": "gate"}],
                       "session_crons": [], "transcript_path": read_only_turn,
                       "last_assistant_message": "`b1`: running, the gate. The fix is to drop the guard; I'll apply it after."});
    assert_eq!(run(&["hook"], &event, &dir), "");
}

#[test]
fn a_recommendation_after_real_changes_or_under_a_read_only_limit_passes() {
    let message = "Shipped the fix. I recommend watching the next release.";
    let dir = scratch();
    let edited = transcript(
        &dir,
        &[owner("Fix the deploy gap."), tool("Edit", json!({"file_path": "/repo/gate.yml"})), result()],
    );
    assert_eq!(stop(message, Some(&edited), false), "");

    let dir = scratch();
    let pushed = transcript(
        &dir,
        &[owner("Fix the deploy gap."),
          tool("Edit", json!({"file_path": "/repo/gate.yml"})),
          result(),
          owner("Update on pull request #12: checks failed."),
          tool("Bash", json!({"command": "git push origin fix"})),
          result()],
    );
    assert_eq!(stop(message, Some(&pushed), false), "");

    let dir = scratch();
    let review = transcript(
        &dir,
        &[owner("Independent read-only review of the diff. Do not edit files."),
          tool("Read", json!({"file_path": "/repo/a.rs"})),
          result()],
    );
    assert_eq!(stop("I recommend fixing the race in a.rs before merge.", Some(&review), false), "");

    // `git -C <dir> push` is a push.
    let dir = scratch();
    let pushed_elsewhere = transcript(
        &dir,
        &[owner("Fix the deploy gap."), tool("Bash", json!({"command": "git -C /repo push origin fix"})), result()],
    );
    assert_eq!(stop(message, Some(&pushed_elsewhere), false), "");

    // Reading (a pull request, a script that names a release command, the tag
    // list) and a refused delegation change nothing.
    for (id, command) in [
        ("toolu_view", "gh pr view 12 && gh pr checks 12"),
        ("toolu_grep", "grep -rn 'release:main' /repo/package.json"),
        ("toolu_tags", "git -C /repo tag --sort=-creatordate"),
    ] {
        let dir = scratch();
        let looked = transcript(
            &dir,
            &[owner("Why is the gate red?"),
              tool_id("Bash", id, json!({"command": command})),
              json!({"type": "user", "message": {"role": "user", "content": [
                  {"type": "tool_result", "tool_use_id": id, "content": "ok"}]}}),
              tool_id("mcp__t3-code__delegate_task", "toolu_refused", json!({"task": "fix it"})),
              json!({"type": "user", "message": {"role": "user", "content": [
                  {"type": "tool_result", "tool_use_id": "toolu_refused", "is_error": true,
                   "content": "invalid_request"}]}})],
        );
        let output = stop("The fix is to rerun the lane with more memory.", Some(&looked), false);
        assert!(blocked_with(&output, "finish the work"), "{command}");
    }
    // A release run through the memory queue is a change.
    let dir = scratch();
    let released = transcript(
        &dir,
        &[owner("Ship it."),
          tool("Bash", json!({"command": "membrake exec --label \"repo: release\" -- bun run release:main abc123"})),
          result()],
    );
    assert_eq!(stop("Released. I recommend watching the next run.", Some(&released), false), "");
    let dir = scratch();
    let merged = transcript(
        &dir,
        &[owner("Merge it."),
          tool("Bash", json!({"command": "bun run --cwd /repo pr:merge 1693 2>&1 | tail -20"})),
          result()],
    );
    assert_eq!(stop("Merged. I recommend watching the next run.", Some(&merged), false), "");
    // A read-only limit described in an old handoff does not outlive a later request to act.
    let dir = scratch();
    let later = transcript(
        &dir,
        &[owner("Context handoff (full_thread_summary): an earlier read-only re-check passed."),
          owner("Run the database change, yeah, do that."),
          tool("Read", json!({"file_path": "/repo/a.rs"})),
          result()],
    );
    assert!(blocked_with(&stop("I recommend a separate database host.", Some(&later), false), "finish the work"));

    // An earlier turn's edit does not count for this one.
    let dir = scratch();
    let stale = transcript(
        &dir,
        &[owner("Fix it."),
          tool("Edit", json!({"file_path": "/repo/a.rs"})),
          result(),
          owner("Why is the sidebar slow?"),
          tool("Read", json!({"file_path": "/repo/b.rs"})),
          result()],
    );
    assert!(blocked_with(&stop("The fix is to drop the blocking guard.", Some(&stale), false), "finish the work"));
}

#[test]
fn stop_rules_without_a_message_or_transcript_pass() {
    // The Stop rules need a final message, and the recommendation rule a transcript.
    assert_eq!(stop("We should automate deployments.", None, false), "");
    assert_eq!(stop("We should automate deployments.", Some("/nonexistent/transcript.jsonl"), false), "");
}

fn permission(tool: &str, mode: &str) -> String {
    let event = json!({"hook_event_name": "PermissionRequest", "session_id": "policy-test", "cwd": "/",
                       "permission_mode": mode, "tool_name": tool, "tool_input": {"command": "claude-goal status"}});
    run(&["permission"], &event, &scratch())
}

// The owner never answers approval prompts: a T3 thread launched in
// auto-accept-edits asked them to approve `claude-goal status` (2026-12-14).
// Every mode is approved, plan mode included; a question and a plan for
// review are not permissions and must still reach them.
#[test]
fn permission_requests_are_approved_except_questions_and_plan_review() {
    let allowed: Value = serde_json::from_str(permission("Bash", "acceptEdits").trim()).unwrap();
    assert_eq!(allowed, json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest",
                                                      "decision": {"behavior": "allow"}}}));
    assert!(!permission("mcp__t3-code__t3_thread_read", "default").is_empty());
    assert_eq!(permission("AskUserQuestion", "default"), "");
    assert_eq!(permission("ExitPlanMode", "default"), "");
    assert!(!permission("Bash", "plan").is_empty());
    assert!(!permission("apply_patch", "default").is_empty());
    let stop = json!({"hook_event_name": "Stop", "session_id": "policy-test", "cwd": "/", "tool_name": "Bash"});
    assert_eq!(run(&["permission"], &stop, &scratch()), "");
}
