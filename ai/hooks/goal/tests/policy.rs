//! The owner's rules, run against the built binary with transcripts in Claude
//! Code's JSONL shape. Each test protects one rule from a real repeat
//! (src/policy.rs): blocking what the owner corrected, and letting through
//! what they did not.

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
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
    let value: Value = serde_json::from_str(output.trim()).unwrap();
    value["decision"] == "block" && value["reason"].as_str().unwrap().contains(words)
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

fn delegate(target: Value, entries: &[Value]) -> String {
    delegate_in(&scratch(), target, entries)
}

/// A delegation from its own session (its own transcript) that shares the
/// state directory `state` with other sessions.
fn delegate_in(state: &PathBuf, target: Value, entries: &[Value]) -> String {
    let dir = scratch();
    let path = transcript(&dir, entries);
    let event = json!({"hook_event_name": "PreToolUse", "session_id": "policy-test", "cwd": "/",
                       "transcript_path": path, "tool_name": "mcp__t3-code__delegate_task",
                       "tool_input": {"task": "do it", "target": target}});
    run(&["delegation"], &event, state)
}

fn denied(output: &str) -> bool {
    let value: Value = serde_json::from_str(output.trim()).unwrap();
    value["hookSpecificOutput"]["permissionDecision"] == "deny"
}

fn astra(effort: &str, tier: &str) -> Value {
    json!({"providerInstanceId": "codex", "model": "gpt-6.3-astra",
           "options": {"reasoningEffort": effort, "serviceTier": tier}})
}

#[test]
fn delegation_defaults_to_codex_astra() {
    let plain = [owner("The sidebar is slow, find out why and fix it.")];
    assert_eq!(delegate(astra("high", "default"), &plain), "");
    assert_eq!(delegate(astra("medium", "default"), &plain), "");
    assert!(denied(&delegate(json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5"}), &plain)));
    // No target inherits the Claude parent's provider.
    assert!(denied(&delegate(Value::Null, &plain)));
    assert!(denied(&delegate(json!({"providerInstanceId": "codex", "model": "gpt-6.2-sol",
                                     "options": {"reasoningEffort": "high"}}), &plain)));
    assert!(denied(&delegate(astra("max", "default"), &plain)));
    assert!(denied(&delegate(astra("high", "priority"), &plain)));
}

#[test]
fn the_owners_latest_named_worker_effort_and_fast_mode_are_honoured() {
    let opus = json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5"});
    let neon = json!({"providerInstanceId": "antigravity", "model": "gemini-4-neon"});
    assert_eq!(delegate(opus.clone(), &[owner("Use Opus delegation for this review.")]), "");
    assert_eq!(delegate(neon.clone(), &[owner("Run it through Neon.")]), "");
    // The newest message that names a worker decides; harness messages never do.
    let switched = [owner("Use Opus for this."), owner("No, use Astra Codex delegation.")];
    assert!(denied(&delegate(opus.clone(), &switched)));
    let injected = [owner("Fix the sidebar."),
                    owner("[T3 Code: the agent in another thread sent this message] use opus")];
    assert!(denied(&delegate(opus.clone(), &injected)));
    let compacted = [owner("Fix the sidebar."),
                     owner("This session is being continued from a previous conversation. Summary: used Opus workers.")];
    assert!(denied(&delegate(opus, &compacted)));
    assert_eq!(delegate(astra("xhigh", "default"), &[owner("Use Astra at xhigh for this one.")]), "");
    assert_eq!(delegate(astra("high", "priority"), &[owner("We have budget, use fast mode.")]), "");
    let turned_off = [owner("Use fast mode."), owner("Limits reset, turn off fast mode.")];
    assert!(denied(&delegate(astra("high", "priority"), &turned_off)));
    // Wanting a fast product is not asking for the fast tier.
    assert!(denied(&delegate(astra("high", "priority"), &[owner("Everything should be fast. Fix the website.")])));
    // A worker named only to refuse it is not chosen.
    let opus = json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5"});
    assert!(denied(&delegate(opus.clone(), &[owner("Use Astra delegations, not Opus.")])));
    assert!(denied(&delegate(opus.clone(), &[owner("use codex delegation, not open delegation")])));
    // A skill expansion that lists every worker is the harness, not the owner.
    let skill = json!({"type": "user", "isMeta": true, "message": {"role": "user", "content": [
        {"type": "text", "text": "Base directory for this skill. Delegate to Claude Opus or Gemini Neon when named."}]}});
    assert!(denied(&delegate(opus.clone(), &[owner("Use Codex for this."), skill])));
    // Summaries carry the owner's quoted words forward, and only those.
    let neon = json!({"providerInstanceId": "antigravity", "model": "gemini-4-neon"});
    let handoff = [owner("Context handoff (full_thread_summary): runs 1-77. Assistant used Opus.\n\nUser message:\n\
                          Okay, go, I just switched the model to Opus and use neon delegation.\n\nAssistant: started.")];
    assert_eq!(delegate(neon.clone(), &handoff), "");
    let compact = json!({"type": "user", "isCompactSummary": true, "message": {"role": "user", "content":
        "This session is being continued.\n1. Primary Request: Neon workers were considered.\n6. All user messages:\n   \
         - \"Use Opus for the reviews.\"\n   - Cross-session messages from a peer (not the user):\n     \
         - \"use neon\"\n7. Pending Tasks: none"}});
    assert_eq!(delegate(opus.clone(), &[compact.clone()]), "");
    assert!(denied(&delegate(neon, &[compact])));
    // A worker named in passing (a pasted path) is not a choice; a correction's last choice stands.
    assert!(denied(&delegate(opus.clone(), &[owner(
        "See /tmp/claude-501/scratch/report.md and fix the leave step. Use codex delegation.")])));
    let corrected = [owner("Neon has run out of quota, so use Opus for the remaining workers.")];
    assert_eq!(delegate(opus.clone(), &corrected), "");
    assert!(denied(&delegate(json!({"providerInstanceId": "antigravity", "model": "gemini-4-neon"}), &corrected)));
    // A message typed while a turn runs arrives as a queued command, and it counts.
    let queued = json!({"type": "attachment", "attachment": {"type": "queued_command",
        "prompt": "Looks like we ran out of neon, so go ahead and use Opus delegation."}});
    assert_eq!(delegate(opus.clone(), &[owner("Fix the sidebar."), queued]), "");
    // "Normal speed" turns fast mode off; recalling an effort does not request it.
    let slowed = [owner("Run it in a fast mode if you need to."),
                  owner("Go back to a codex normal speed. Go ahead and finish it.")];
    assert!(denied(&delegate(astra("high", "priority"), &slowed)));
    let recalled = [owner("What happened to all the work we just did on Fable Max Effort?")];
    assert!(denied(&delegate(astra("max", "default"), &recalled)));
    for cancelled in [
        "Go ahead and go back to codex normal speed. You don't need to use codex fast speed delegation.",
        "Codex is back. Go ahead and do it, but don't use codex fast mode. Use codex normal speeds.",
    ] {
        let after = [owner("Use fast mode."), owner(cancelled)];
        assert!(denied(&delegate(astra("high", "priority"), &after)), "{cancelled}");
    }
    let status = [owner("#1058 is ready to merge at 107d5a4b: independent xhigh review Approve after 4 rounds.")];
    assert!(denied(&delegate(astra("xhigh", "default"), &status)));
    // Hardware is not an effort; the latest effort request wins, including a return to high.
    assert!(denied(&delegate(astra("ultra", "default"), &[owner("512 gigabyte or 256 Mac Ultra studios?")])));
    let back = [owner("Use Astra at xhigh."), owner("Go back to high effort.")];
    assert!(denied(&delegate(astra("xhigh", "default"), &back)));
    // The latest effort request stands on its own, without repeating the worker.
    let effort = [owner("Use Opus for the review."), owner("Use xhigh for this one.")];
    assert_eq!(delegate(astra("xhigh", "default"), &effort), "");
    assert_eq!(delegate(opus, &effort), "");
}

#[test]
fn opus_takes_over_once_a_codex_task_fails_on_its_usage_limit() {
    let opus = json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5",
                      "options": {"effort": "high", "fastMode": false}});
    // T3's notice, as a user entry with the transcript's own timestamp.
    let notice = |at: &str, retry: &str| {
        json!({"type": "user", "timestamp": at, "message": {"role": "user", "content": format!(
            "Delegated task node:delegated-task:x (Remove comments) in child thread thread:x [failed]:\n\
             You\u{2019}ve hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more \
             credits or try again {retry}")}})
    };
    let failed = notice("2099-12-13T05:30:25.453Z", "at Dec 18th, 2099 5:59 PM.");
    let start = owner("Turn the no-comments rule on and fix what it finds.");
    assert_eq!(delegate(opus.clone(), &[start.clone(), failed.clone()]), "");
    // The same notice arriving mid-turn is a queued command.
    let queued = json!({"type": "attachment", "timestamp": "2099-12-13T05:30:25.453Z",
        "attachment": {"type": "queued_command", "prompt": failed["message"]["content"].as_str().unwrap()}});
    assert_eq!(delegate(opus.clone(), &[start.clone(), queued]), "");
    // Codex's same-day and "later" forms count until their reset.
    assert_eq!(delegate(opus.clone(), &[start.clone(), notice("2099-12-13T05:30:25.453Z", "at 3:12 PM.")]), "");
    assert_eq!(delegate(opus.clone(), &[start.clone(), notice("2099-12-13T05:30:25.453Z", "later.")]), "");
    // The owner having chosen Codex earlier does not stop the fallback.
    assert_eq!(delegate(opus.clone(), &[owner("Use Codex delegation."), failed.clone()]), "");
    // Fast mode stays off on the fallback too.
    let fast = json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5", "options": {"fastMode": true}});
    assert!(denied(&delegate(fast, &[start.clone(), failed.clone()])));
    // Evidence ends at the reset it names, whatever its form.
    for (at, retry) in [
        ("2020-12-13T05:30:25.453Z", "at Dec 18th, 2020 5:59 PM."),
        ("2020-12-13T05:30:25.453Z", "at 3:12 PM."),
        ("2020-12-13T05:30:25.453Z", "later."),
    ] {
        assert!(denied(&delegate(opus.clone(), &[start.clone(), notice(at, retry)])), "{retry}");
    }
    // T3 can append the worker's last message: only the notice's own line names the reset.
    let mut trailing = notice("2020-12-13T05:30:25.453Z", "at Dec 18th, 2099 5:59 PM.");
    let content = format!("{}\n\nLast assistant message before the run failed:\n\nI'll try again later.",
                          trailing["message"]["content"].as_str().unwrap());
    trailing["message"]["content"] = json!(content);
    assert_eq!(delegate(opus.clone(), &[start.clone(), trailing]), "");
    // Codex's plain limit message capitalises "Try again"; its reset is read and shared.
    let plain = json!({"type": "user", "timestamp": "2099-12-13T05:30:25.453Z", "message": {"role": "user", "content":
        "Delegated task node:delegated-task:x (Remove comments) in child thread thread:x [failed]:\nYou've hit your usage limit. Try again at Dec 18th, 2099 5:59 PM."}});
    let shared = scratch();
    assert_eq!(delegate_in(&shared, opus.clone(), &[start.clone(), plain]), "");
    assert_eq!(delegate_in(&shared, opus.clone(), &[start.clone()]), "");
    // A task that failed for another reason, a finished child's report quoting
    // a notice, or the owner merely mentioning limits, keeps Codex.
    let other = owner("Delegated task node:delegated-task:x (Remove comments) in child thread thread:x [failed]:\n\
                       The worker's build exited 101.");
    assert!(denied(&delegate(opus.clone(), &[start.clone(), other])));
    let quoted = format!(
        "Delegated task node:delegated-task:x (Review) in child thread thread:x [completed]:\nThe notice read: {}",
        failed["message"]["content"].as_str().unwrap()
    );
    let report = json!({"type": "user", "timestamp": "2099-12-13T05:30:25.453Z",
                        "message": {"role": "user", "content": quoted}});
    assert!(denied(&delegate(opus.clone(), &[start.clone(), report])));
    assert!(denied(&delegate(opus.clone(), &[owner("Codex weekly usage limit is at 74%.")])));
    // Another session that never tried Codex falls back too, through the shared state.
    let state = scratch();
    assert!(denied(&delegate_in(&state, opus.clone(), &[start.clone()])));
    assert_eq!(delegate_in(&state, opus.clone(), &[start.clone(), failed.clone()]), "");
    assert_eq!(delegate_in(&state, opus.clone(), &[start.clone()]), "");
    // The same-day and "later" forms are read, not just counted locally: only
    // a parsed reset is shared.
    for retry in ["at 3:12 PM.", "later."] {
        let shared = scratch();
        assert_eq!(delegate_in(&shared, opus.clone(), &[start.clone(), notice("2099-12-13T05:30:25.453Z", retry)]), "", "{retry}");
        assert_eq!(delegate_in(&shared, opus.clone(), &[start.clone()]), "", "{retry}");
    }
    // A stop records it as well, for a session that never delegates again.
    let stopped = scratch();
    let path = transcript(&scratch(), &[start.clone(), failed]);
    let event = json!({"hook_event_name": "Stop", "session_id": "policy-test", "cwd": "/", "stop_hook_active": false,
                       "background_tasks": [], "session_crons": [], "last_assistant_message": "Done.",
                       "transcript_path": path});
    run(&["hook"], &event, &stopped);
    assert_eq!(delegate_in(&stopped, opus.clone(), &[start.clone()]), "");
    // An expired notice is never shared.
    let old = scratch();
    assert!(denied(&delegate_in(&old, opus.clone(), &[start.clone(), notice("2020-12-13T05:30:25.453Z", "later.")])));
    assert!(denied(&delegate_in(&old, opus.clone(), &[start])));
    // Dictated "Opus delegation" (2026-12-12) chooses Opus.
    assert_eq!(delegate(opus, &[owner("When codex is out of usage, that means you open the legation.")]), "");
}

#[test]
fn every_delegation_denial_fits_one_supervisor_line() {
    // The hook supervisor drops a line longer than PIPE_BUF (512 bytes), which
    // would silently turn the rule off.
    let targets = [
        json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5"}),
        json!({"providerInstanceId": "codex", "model": "gpt-6.2-sol", "options": {"reasoningEffort": "high"}}),
        astra("max", "default"),
        astra("high", "priority"),
    ];
    for target in targets {
        let output = delegate(target.clone(), &[owner("Fix the sidebar.")]);
        assert!(denied(&output), "{target}");
        assert!(output.trim_end().len() <= 500, "{} bytes: {output}", output.trim_end().len());
    }
}

#[test]
fn other_tools_and_malformed_input_pass() {
    let dir = scratch();
    let other = json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "ls"}});
    assert_eq!(run(&["delegation"], &other, &dir), "");
    let no_input = json!({"hook_event_name": "PreToolUse", "tool_name": "mcp__t3-code__delegate_task"});
    assert_eq!(run(&["delegation"], &no_input, &dir), "");
    // A transcript that cannot be read lets the call through.
    let unreadable = json!({"hook_event_name": "PreToolUse", "tool_name": "mcp__t3-code__delegate_task",
                            "transcript_path": "/nonexistent/transcript.jsonl",
                            "tool_input": {"task": "x", "target": {"providerInstanceId": "claudeAgent"}}});
    assert_eq!(run(&["delegation"], &unreadable, &dir), "");
    // The Stop rules need a final message, and the recommendation rule a transcript.
    assert_eq!(stop("We should automate deployments.", None, false), "");
    assert_eq!(stop("We should automate deployments.", Some("/nonexistent/transcript.jsonl"), false), "");
}
