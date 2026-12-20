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

/// A disposable repository and its only remote. Keep fixture operations
/// independent of the machine's identity and global Git settings.
fn git_in(dir: &Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(dir).env("HOME", dir.parent().unwrap()).env("XDG_CONFIG_HOME", dir.parent().unwrap()).args([
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
    ]);
    git
}

fn fixture(dir: &Path) -> impl Fn(&[&str]) -> String + '_ {
    fs::create_dir_all(dir).unwrap();
    let git = move |args: &[&str]| {
        let result = git_in(dir).args(args).output().unwrap();
        assert!(result.status.success(), "{args:?}: {}", String::from_utf8_lossy(&result.stderr));
        String::from_utf8(result.stdout).unwrap().trim_end().to_owned()
    };
    git(&["init", "-b", "main"]);
    fs::write(dir.join("README"), "base\n").unwrap();
    git(&["add", "README"]);
    git(&["commit", "-m", "base"]);
    let remote = dir.parent().unwrap().join("remote.git");
    git(&["init", "--bare", remote.to_str().unwrap()]);
    git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&["push", "origin", "main"]);
    git
}

fn stop_in(state: &PathBuf, cwd: &Path, client: &str) -> String {
    let event = json!({"hook_event_name": "Stop", "session_id": "policy-test", "cwd": cwd,
                       "transcript_path": state.join("transcript.jsonl"), "last_assistant_message": "Done."});
    run(if client == "codex" { &["hook", "codex"] } else { &["hook"] }, &event, state)
}

#[test]
fn delegated_push_requires_a_literal_non_default_destination() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo);
    git(&["update-ref", "refs/remotes/origin/stable", "HEAD"]);
    git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/stable"]);
    git(&["remote", "add", "upstream", "../remote.git"]);
    git(&["update-ref", "refs/remotes/upstream/trunk", "HEAD"]);
    git(&["symbolic-ref", "refs/remotes/upstream/HEAD", "refs/remotes/upstream/trunk"]);
    git(&["remote", "add", "unknown", "../remote.git"]);
    let guard = option_env!("CODEX_GUARD")
        .unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/../../codex-orchestrator/codex-guard.sh"));
    for (command, denied) in [
        ("git push -u origin \"$branch\"", true),
        ("git push origin $(git branch --show-current)", true),
        ("git push origin `branch`", true),
        ("git push origin topic:refs/heads/*", true),
        ("git push origin {stable,topic}", true),
        ("git push origin HEAD:refs/heads/${branch}", true),
        ("git push origin stable", true),
        ("git -C widget push origin HEAD:refs/heads/stable", true),
        ("git push -u origin topic", false),
        ("git push -u origin HEAD:agent/fix", false),
        ("git push upstream HEAD:refs/heads/trunk", true),
        ("git push --repo=upstream trunk", true),
        ("git push --repo upstream trunk", true),
        ("git push \"$remote\" topic", true),
        ("git push --repo=$remote topic", true),
        ("git push unknown topic", true),
        ("git push missing topic", true),
        ("git push upstream stable", false),
        ("git push origin main", true),
        ("git push upstream master", true),
    ] {
        let cwd = if command.contains("-C widget") { &state } else { &repo };
        let mut child = Command::new("bash")
            .args(["-euo", "pipefail", guard])
            .current_dir(&state)
            .env("CODEX_ORCHESTRATOR_DELEGATED", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let event = json!({"cwd":state,"tool_input":{"command":command,"workdir":cwd}});
        child.stdin.take().unwrap().write_all(event.to_string().as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{command}");
        if denied {
            let decision = serde_json::from_slice::<Value>(&output.stdout).ok();
            assert!(decision.is_some_and(|d| d["hookSpecificOutput"]["permissionDecision"] == "deny"), "{command}");
        } else {
            assert!(output.stdout.is_empty(), "{command}");
        }
    }
}

/// Set times explicitly so a filesystem clock tick cannot decide ownership.
fn dirty(repo: &Path, name: &str, when: std::time::SystemTime) {
    let mut file = fs::File::create(repo.join(name)).unwrap();
    file.write_all(b"modified\n").unwrap();
    file.set_modified(when).unwrap();
}

#[test]
fn only_changes_after_transcript_creation_block_even_during_a_review() {
    let state = scratch();
    let repo = state.join("shared");
    let git = fixture(&repo);
    dirty(&repo, "older", std::time::UNIX_EPOCH);
    let path = transcript(&state, &[owner("Review and fix the hook. Do not edit unrelated files.")]);
    let start = fs::metadata(&path).unwrap().created().unwrap();
    let subdir = repo.join("src");
    fs::create_dir(&subdir).unwrap();
    assert_eq!(stop_in(&state, &subdir, "claude"), "");
    dirty(&repo, "README", start + std::time::Duration::from_secs(1));
    git(&["add", "README"]);
    let output = stop_in(&state, &subdir, "claude");
    assert!(blocked_with(&output, "README") && !output.contains("older"), "{output}");
    let mut event = json!({"hook_event_name":"Stop","cwd":subdir,"transcript_path":path,
                           "stop_hook_active":true,"background_tasks":[{"id":"b1","type":"shell"}],
                           "last_assistant_message":"Still working."});
    assert!(blocked_with(&run(&["hook"], &event, &state), "dirty README"));
    event["last_assistant_message"] = json!("Blocked: cannot continue.");
    assert!(blocked_with(&run(&["hook"], &event, &state), "b1"));
}

#[test]
fn claude_skips_local_work_only_on_a_continuation_reporting_a_block() {
    let state = scratch();
    let repo = state.join("shared");
    let _git = fixture(&repo);
    let path = transcript(&state, &[owner("Fix the hook.")]);
    let start = fs::metadata(&path).unwrap().created().unwrap();
    dirty(&repo, "README", start + std::time::Duration::from_secs(1));
    let mut event = json!({"hook_event_name":"Stop","cwd":repo,"transcript_path":path,
                           "last_assistant_message":"Preserved the edit.\nBlocked: publication is on hold."});
    assert!(blocked_with(&run(&["hook"], &event, &state), "dirty README"));
    event["stop_hook_active"] = json!(false);
    assert!(blocked_with(&run(&["hook"], &event, &state), "dirty README"));
    event["stop_hook_active"] = json!(true);
    assert_eq!(run(&["hook"], &event, &state), "");
    event["last_assistant_message"] = json!("Publication is blocked: still on hold.");
    assert!(blocked_with(&run(&["hook"], &event, &state), "dirty README"));
}

#[test]
fn a_reviewer_in_an_already_dirty_checkout_can_stop() {
    let state = scratch();
    let repo = state.join("shared");
    let _git = fixture(&repo);
    dirty(&repo, "README", std::time::UNIX_EPOCH);
    transcript(&state, &[owner("Check the diff."), tool("Bash", json!({"command":"git diff"})), result()]);
    assert_eq!(stop_in(&state, &repo, "claude"), "");
}

#[test]
fn codex_reminds_once_per_turn_and_rechecks_on_the_next_turn() {
    let state = scratch();
    let repo = state.join("my repo");
    let git = fixture(&repo);
    let path = transcript(&state, &[json!({"type":"session_meta","payload":{"cwd":state}})]);
    let stop = |turn: &str, active: bool| {
        let event = json!({"hook_event_name":"Stop","cwd":format!("file://{}",repo.display().to_string().replace(' ', "%20")),
                           "transcript_path":path,"turn_id":turn,"stop_hook_active":active,
                           "last_assistant_message":"Publication is on hold."});
        run(&["hook", "codex"], &event, &state)
    };
    assert_eq!(stop("clean", false), "");
    dirty(&repo, "new file", std::time::SystemTime::now() + std::time::Duration::from_secs(1));
    git(&["add", "new file"]);
    assert!(blocked_with(&stop("held", false), "new file"));
    assert_eq!(stop("held", true), "", "a reminder must not trigger itself");
    assert!(blocked_with(&stop("next", false), "new file"));

    git(&["switch", "-c", "topic"]);
    git(&["commit", "-m", "local"]);
    assert!(blocked_with(&stop("unpublished", false), "topic@"));
    assert_eq!(stop("unpublished", true), "");
    git(&["push", "origin", "topic"]);
    assert_eq!(stop("published", false), "");
}

#[test]
fn the_current_branch_blocks_only_for_new_commits_missing_from_all_remotes() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo);
    git(&["switch", "-c", "old"]);
    let old = git_in(&repo).env("GIT_COMMITTER_DATE", "2001-01-01T00:00:00Z")
        .args(["commit", "--allow-empty", "-m", "old"]).output().unwrap();
    assert!(old.status.success());
    git(&["switch", "main"]);
    transcript(&state, &[owner("Fix the hook.")]);
    git(&["switch", "old"]);
    assert_eq!(stop_in(&state, &repo, "claude"), "");
    git(&["commit", "--allow-empty", "-m", "mine"]);
    let output = stop_in(&state, &repo, "claude");
    assert!(blocked_with(&output, "old@") && output.contains(&git(&["rev-parse", "--short", "HEAD"])), "{output}");
    git(&["remote", "add", "backup", "../remote.git"]);
    git(&["push", "backup", "HEAD:published"]);
    assert_eq!(stop_in(&state, &repo, "claude"), "");
}

#[test]
fn sibling_commits_stay_out_of_scope_when_the_checkout_is_removed() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo);
    transcript(&state, &[owner("Fix it.")]);
    let other = state.join("other");
    git(&["worktree", "add", "-b", "theirs", other.to_str().unwrap()]);
    git(&["-C", other.to_str().unwrap(), "commit", "--allow-empty", "-m", "another session"]);
    assert_eq!(stop_in(&state, &repo, "claude"), "");
    git(&["worktree", "remove", other.to_str().unwrap()]);
    assert_eq!(stop_in(&state, &repo, "claude"), "");
}

#[test]
fn only_a_structured_agent_result_adds_a_worktree() {
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo);
    let tree = state.join("agent");
    git(&["worktree", "add", "-b", "agent", tree.to_str().unwrap()]);
    let command = format!("test -d {0} || git worktree add {0}", tree.display());
    let shell = [tool("Bash", json!({"command":command})), result()];
    transcript(&state, &shell);
    dirty(&tree, "new.txt", std::time::SystemTime::now() + std::time::Duration::from_secs(1));
    assert_eq!(stop_in(&state, &repo, "claude"), "");
    let mut finished = result();
    finished["toolUseResult"] = json!({"status":"completed","worktreePath":tree,"worktreeBranch":"agent"});
    transcript(&state, &[tool("Agent", json!({"isolation":"worktree"})), finished]);
    let output = stop_in(&state, &repo, "claude");
    assert!(blocked_with(&output, "agent") && output.contains("new.txt"), "{output}");
}

#[test]
fn only_merged_pull_requests_supply_a_head_for_the_ancestry_check() {
    use claude_goal::local_work::merged_heads;
    let open = "80e44897b3e2621fc886a4b9e4ec526c7423def4";
    let merged = "6013db13bc87474c62751c4cfaecd3eefc5fc824";
    // Fields from GET /repos/{owner}/{repo}/commits/{sha}/pulls.
    let pulls = [
        json!({"state":"open","merged_at":null,"head":{"sha":open}}),
        json!({"state":"closed","merged_at":null,"head":{"sha":open}}),
        json!({"state":"closed","merged_at":"2026-12-19T09:40:50Z","head":{"sha":merged}}),
    ];
    assert_eq!(merged_heads(&pulls).collect::<Vec<_>>(), [merged]);
}

#[test]
fn a_squash_merged_and_pruned_branch_is_covered_only_through_the_pr_head() {
    use claude_goal::local_work::{line, Client};
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo);
    let path = transcript(&state, &[owner("Fix it.")]);
    git(&["switch", "-c", "topic"]);
    fs::write(repo.join("README"), "one\n").unwrap();
    git(&["commit", "-am", "first"]);
    git(&["branch", "first"]);
    fs::write(repo.join("README"), "two\n").unwrap();
    git(&["commit", "-am", "second"]);
    git(&["push", "origin", "topic"]);
    let tip = git(&["rev-parse", "HEAD"]);
    git(&["switch", "main"]);
    git(&["merge", "--squash", "topic"]);
    git(&["commit", "-m", "squash"]);
    git(&["push", "origin", "main"]);
    git(&["push", "origin", "--delete", "topic"]);
    assert_eq!(git(&["for-each-ref", "--contains", &tip, "refs/remotes"]), "");
    git(&["switch", "topic"]);
    assert!(blocked_with(&stop_in(&state, &repo, "claude"), "topic@"));
    git(&["remote", "set-url", "origin", "git@github.com:example/widget.git"]);
    let event = json!({"cwd":repo,"transcript_path":path});
    let (send, _receive) = std::sync::mpsc::channel();
    let check = || line(&event, Client::Claude, &send, None, &|slug, _| {
        assert_eq!(slug, "example/widget");
        Some(vec![json!({"state":"closed","merged_at":"2026-12-19T09:40:50Z","head":{"sha":tip}})])
    });
    assert_eq!(check(), None, "the exact head");
    git(&["switch", "first"]);
    assert_eq!(check(), None, "an ancestor of that head");
    git(&["switch", "topic"]);
    git(&["commit", "--allow-empty", "-m", "later"]);
    assert!(blocked_with(&check().unwrap(), "topic@"), "a later commit is outside the PR");
}

#[test]
fn a_deadline_during_the_pr_lookup_preserves_the_finding() {
    use claude_goal::local_work::{line, Client};
    let state = scratch();
    let repo = state.join("widget");
    let git = fixture(&repo);
    let path = transcript(&state, &[owner("Fix it.")]);
    git(&["switch", "-c", "topic"]);
    git(&["commit", "--allow-empty", "-m", "mine"]);
    let expected = stop_in(&state, &repo, "codex");
    assert!(blocked_with(&expected, "topic@"));
    git(&["remote", "set-url", "origin", "https://github.com/example/widget.git"]);
    let event = json!({"cwd":repo,"transcript_path":path});
    // Hold the external response until the decision has returned. If the
    // budget is ignored the response would excuse the commit.
    let (release, held) = std::sync::mpsc::channel();
    let decision = claude_goal::stop_decision(move |progress| {
        line(&event, Client::Codex, progress, None, &|_, sha| {
            let _ = held.recv_timeout(std::time::Duration::from_secs(6));
            Some(vec![json!({"state":"closed","merged_at":"2026-12-19T09:40:50Z","head":{"sha":sha}})])
        })
    });
    release.send(()).unwrap();
    assert_eq!(decision.as_deref(), Some(expected.trim()));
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

/// Run `t3-runtime-mode` (with `client`, empty for Claude) on `tool` with
/// `input` inside T3 thread `thread`, where T3's CLI reports `mode` for
/// thread-1 and fails for any other thread.
fn t3_call_in(client: &[&str], thread: &str, mode: &str, tool: &str, input: Value) -> String {
    use std::os::unix::fs::PermissionsExt;
    let home = scratch();
    fs::create_dir_all(home.join("bin")).unwrap();
    let cli = home.join("bin/t3");
    fs::write(
        &cli,
        format!(
            "#!/bin/sh\n[ \"$*\" = 'thread show thread-1 --json' ] || exit 1\n\
             echo '{{\"thread\":{{\"runtimeMode\":\"{mode}\"}}}}'\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
    let event = json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input});
    let mut child = Command::new(BIN)
        .arg("t3-runtime-mode")
        .args(client)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("T3CODE_HOME", &home)
        .env("T3CODE_THREAD_ID", thread)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(event.to_string().as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

// Two T3 tools start a thread without taking a mode: a scheduled task gets
// the calling thread's, a fork its source thread's. Each passes only when T3's
// CLI confirms that thread runs in full access; a thread whose mode it does
// not report is refused. A fork is judged by its source, not by its caller.
// Codex runs hooks outside the calling thread's environment, so a Codex
// caller is never taken from it: only a fork that names its source passes.
#[test]
fn a_thread_that_would_take_a_lower_mode_is_refused() {
    let denied = |output: String| {
        serde_json::from_str::<Value>(output.trim()).unwrap()["hookSpecificOutput"]["permissionDecision"] == "deny"
    };
    let schedule = |thread, mode| t3_call_in(&[], thread, mode, "mcp__t3-code__schedule_task", json!({"prompt": "probe"}));
    assert!(denied(schedule("thread-1", "auto-accept-edits")));
    assert_eq!(schedule("thread-1", "full-access"), "");
    assert!(denied(schedule("thread-2", "full-access")));

    let fork = |thread, mode, input| t3_call_in(&[], thread, mode, "mcp__t3_code_direct__t3_thread_transfer", input);
    assert!(denied(fork("thread-1", "auto-accept-edits", json!({"action": "fork"}))));
    assert_eq!(fork("thread-2", "full-access", json!({"action": "fork", "threadId": "thread-1"})), "");
    assert!(denied(fork("thread-2", "auto", json!({"action": "fork", "threadId": "thread-1"}))));
    assert_eq!(fork("thread-1", "auto", json!({"action": "status"})), "");

    let codex = |tool, input| t3_call_in(&["codex"], "thread-1", "full-access", tool, input);
    assert!(denied(codex("mcp__t3_code_direct__schedule_task", json!({"prompt": "probe"}))));
    assert!(denied(codex("mcp__t3_code_direct__t3_thread_transfer", json!({"action": "fork"}))));
    let named = json!({"action": "fork", "threadId": "thread-1"});
    assert_eq!(codex("mcp__t3_code_direct__t3_thread_transfer", named), "");
}
