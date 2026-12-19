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

fn delegation(input: Value, entries: &[Value]) -> String {
    let dir = scratch();
    let path = transcript(&dir, entries);
    let event = json!({"hook_event_name": "PreToolUse", "session_id": "policy-test", "cwd": "/",
                       "transcript_path": path, "tool_name": "mcp__t3-code__delegate_task",
                       "tool_input": input});
    run(&["delegation"], &event, &dir)
}

fn delegate(target: Value, entries: &[Value]) -> String {
    delegation(json!({"role": "implementation", "task": "Fix the sidebar.", "target": target}), entries)
}

const REVIEW: &str = "# Assignment: Independent read-only review of the final diff\n\
    ## OBJECTIVE\nReview the fix and report findings only. Do not edit, commit or push.\n\
    Original requirement: Fix the sidebar and add a regression test.";

fn review(target: Value, entries: &[Value]) -> String {
    delegation(json!({"role": "review", "task": REVIEW, "target": target}), entries)
}

fn denied(output: &str) -> bool {
    let value: Value = serde_json::from_str(output.trim()).unwrap_or(Value::Null);
    value["hookSpecificOutput"]["permissionDecision"] == "deny"
}

fn astra(effort: &str, tier: &str) -> Value {
    json!({"providerInstanceId": "codex", "model": "gpt-6.3-astra",
           "options": {"reasoningEffort": effort, "serviceTier": tier}})
}

#[test]
fn delegation_defaults_to_astra_xhigh_standard_for_workers() {
    let plain = [owner("The sidebar is slow, find out why and fix it.")];
    for role in ["implementation", "research", "test", "design", "general"] {
        let input = json!({"role": role, "task": "Investigate the sidebar.", "target": astra("xhigh", "default")});
        assert_eq!(delegation(input, &plain), "", "{role}");
    }
    assert!(denied(&delegate(astra("high", "default"), &plain)));
    assert!(denied(&delegate(astra("medium", "default"), &plain)));
    assert!(denied(&delegate(json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5"}), &plain)));
    // No target inherits the Claude parent's provider.
    assert!(denied(&delegate(Value::Null, &plain)));
    let mut sol = astra("xhigh", "default");
    sol["model"] = json!("gpt-6.2-sol");
    assert!(denied(&delegate(sol, &[owner("Use Codex delegation.")])));
    let mut incomplete = astra("xhigh", "default");
    incomplete["options"] = json!({"reasoningEffort": "xhigh"});
    assert!(denied(&delegate(incomplete, &plain)));
    assert!(denied(&delegate(astra("max", "default"), &plain)));
    assert!(denied(&delegate(astra("xhigh", "priority"), &plain)));
}

fn neon() -> Value {
    json!({"providerInstanceId": "antigravity", "model": "gemini-4-neon", "options": {"thought_level": "high"}})
}

#[test]
fn independent_review_defaults_to_neon_high_only() {
    assert_eq!(review(neon(), &[]), "");
    let task = "# Assignment: Independent read-only review of the changes\n\
        ## ORIGINAL REQUIREMENT\nFix the sidebar and add tests.\n\
        ## ALLOWED WRITE SCOPE\nNone. Do not edit, commit, push, merge, or deploy.";
    assert_eq!(delegation(json!({"role": "review", "task": task, "target": neon()}), &[]), "");
    assert!(denied(&review(astra("xhigh", "default"), &[])));
    for (key, value) in [
        ("providerInstanceId", json!("codex")),
        ("model", json!("gemini-4-neon-high")),
        ("options", json!({})),
        ("options", json!({"thought_level": "xhigh"})),
        ("options", json!({"thought_level": "high", "fastMode": true})),
    ] {
        let mut target = neon();
        target[key] = value;
        assert!(denied(&review(target, &[])), "{key}");
    }
}

#[test]
fn a_review_title_or_a_read_only_mention_does_not_authorize_a_neon_worker() {
    for role in ["implementation", "research", "test", "design", "general", "Review"] {
        let input = json!({"role": role, "title": "Review", "task": REVIEW, "target": neon()});
        assert!(denied(&delegation(input, &[])), "{role}");
    }
    assert!(denied(&delegation(json!({"task": REVIEW, "target": neon()}), &[])));
    for task in [
        "Fix the sidebar. Then request an independent read-only review.",
        "Review the diff and edit the files.",
        "Independent read-only review of the diff. Then fix any issues.",
        "Independent read-only review of the diff. If you find issues, fix them.",
        "Independent read-only review of the diff. Make edits as needed.",
        "Independent read-only review of the diff. You may edit the files.",
        "Independent read-only review. Original requirement: Fix it. Now edit the files.",
        "# Assignment: Independent read-only review\n## OBJECTIVE\nImplement the changes.",
        "# Assignment: Independent read-only review\nDo not commit, but update the code and add tests.",
        "# Assignment: Independent read-only review\n## ALLOWED WRITE SCOPE\nsrc/main.rs",
        "# Assignment: Independent read-only review\n## ALLOWED WRITE SCOPE: src/main.rs",
        "# Assignment: Independent read-only review\n## ALLOWED WRITE SCOPE\nFiles: src/main.rs",
    ] {
        let input = json!({"role": "review", "title": "Read-only review", "task": task, "target": neon()});
        assert!(denied(&delegation(input, &[])), "{task}");
    }
}

#[test]
fn owner_choices_are_scoped_to_the_role_and_model() {
    let opus = json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5"});
    let workers = [owner("Use Opus for implementation.")];
    assert_eq!(delegate(opus.clone(), &workers), "");
    assert!(denied(&review(opus.clone(), &workers)));
    assert_eq!(review(neon(), &workers), "");
    let reviewers = [owner("Use Opus delegation for this review.")];
    assert_eq!(review(opus.clone(), &reviewers), "");
    assert!(denied(&delegate(opus.clone(), &reviewers)));
    assert_eq!(delegate(astra("xhigh", "default"), &reviewers), "");
    let both = [owner("Use Opus for implementation and Astra high for review.")];
    assert_eq!(delegate(opus.clone(), &both), "");
    assert_eq!(review(astra("high", "default"), &both), "");
    assert!(denied(&review(neon(), &both)));
    assert!(denied(&review(astra("xhigh", "default"), &both)));
    assert!(denied(&delegate(astra("high", "default"), &both)));
    let review_only = [owner("Use GPT-6.3 Astra high for the final independent review.")];
    assert_eq!(review(astra("high", "default"), &review_only), "");
    assert!(denied(&review(neon(), &review_only)));
    assert_eq!(delegate(astra("xhigh", "default"), &review_only), "");
    assert!(denied(&delegate(astra("high", "default"), &review_only)));
    let review_first = [owner("For the code review, use Opus.")];
    assert_eq!(review(opus.clone(), &review_first), "");
    assert!(denied(&delegate(opus.clone(), &review_first)));
    let design_review = [owner("Use Opus for the design review.")];
    assert_eq!(review(opus.clone(), &design_review), "");
    assert!(denied(&delegation(json!({"role": "design", "task": "Design the sidebar.", "target": opus}), &design_review)));
    let policy = [owner("Fix the Claude T3 delegation policy that refused Gemini 4 Neon high independent review.")];
    assert_eq!(review(neon(), &policy), "");
    let refused = [owner("Do not use Gemini 4 Neon for implementation.")];
    assert!(denied(&delegate(neon(), &refused)));
    assert_eq!(delegate(astra("xhigh", "default"), &refused), "");
    let explicit = [owner("Use Neon for implementation.")];
    assert_eq!(delegate(neon(), &explicit), "");
    for request in ["Use Neon for the final review.", "Use Neon for the PR review.", "Use Neon for a security review."] {
        let final_review = [owner(request)];
        assert!(denied(&delegate(neon(), &final_review)));
        assert_eq!(delegate(astra("xhigh", "default"), &final_review), "");
        assert_eq!(review(neon(), &final_review), "");
    }
    let mut wrong = neon();
    wrong["model"] = json!("another-model");
    assert!(denied(&delegate(wrong, &explicit)));
    let input = json!({"role": "research", "task": "Compare the options.", "target": neon()});
    assert!(denied(&delegation(input, &explicit)));
    let mut hard = neon();
    hard["options"]["thought_level"] = json!("xhigh");
    let explicit = [owner("Use Neon at xhigh for implementation.")];
    assert_eq!(delegate(hard.clone(), &explicit), "");
    assert!(denied(&review(hard, &explicit)));
    assert_eq!(review(neon(), &explicit), "");
}

#[test]
fn availability_keeps_the_last_assignment_for_each_role() {
    let reversed = owner("Use Neon for implementation. Use Codex for review.");
    for status in [
        "We have Neon now.",
        "We also have the Neon workers.",
        "I have access to Gemini 4 Neon high.",
        "We now have access to Gemini.",
        "Do we still have Neon?",
    ] {
        let entries = [reversed.clone(), owner(&format!("Use Codex to build a sample. {status} Review with Neon."))];
        assert_eq!(delegate(astra("xhigh", "default"), &entries), "", "{status}");
        assert!(denied(&delegate(neon(), &entries)));
        assert_eq!(review(neon(), &entries), "");
        assert!(denied(&review(astra("high", "default"), &entries)));
    }
}

#[test]
fn imperative_have_overrides_only_the_named_role() {
    for request in [
        "Have Neon build a sample. Have Codex review it.",
        "Now have Neon build a sample. Also have Codex review it.",
        "Can you have Neon implement this? Please have Codex review it.",
    ] {
        let entries = [
            owner("Use Codex for implementation. Review with Neon."),
            owner(request),
            owner("Do not have Codex build it. Never have Neon review it."),
            owner("[T3 Code: relayed] Use Codex for implementation. Review with Neon."),
            json!({"type":"assistant","message":{"role":"assistant","content":"Use Codex for implementation."}}),
        ];
        assert_eq!(delegate(neon(), &entries), "", "{request}");
        assert!(denied(&delegate(astra("xhigh", "default"), &entries)));
        assert_eq!(review(astra("high", "default"), &entries), "", "{request}");
        assert!(denied(&review(neon(), &entries)));
        let research = json!({"role":"research", "task":"Compare two formats.", "target":neon()});
        assert!(denied(&delegation(research, &entries)), "{request}");
    }
}

#[test]
fn alternatives_do_not_choose_a_provider_or_effort() {
    for mention in [
        "Why was the sample using Codex or Neon?",
        "Explain why the sample was using Codex or Neon high.",
        "Can you explain why the sample was using Neon?",
        "Use Codex or Gemini 4 Neon for implementation.",
        "Use Astra high or Neon for implementation.",
    ] {
        let entries = [owner("Use Codex delegation for implementation."), owner(mention)];
        assert_eq!(delegate(astra("xhigh", "default"), &entries), "", "{mention}");
        assert!(denied(&delegate(neon(), &entries)));
    }
    let entries = [owner("Review with Codex."), owner("Using Codex or Neon for review?")];
    assert_eq!(review(astra("high", "default"), &entries), "");
    assert!(denied(&review(neon(), &entries)));
}

#[test]
fn the_owners_latest_named_worker_effort_and_fast_mode_are_honoured() {
    let opus = json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5"});
    assert_eq!(delegate(neon(), &[owner("Run it through Neon.")]), "");
    assert_eq!(delegate(neon(), &[owner("Run it on Neon.")]), "");
    // The newest message that names a worker decides; harness messages never do.
    let switched = [owner("Use Opus for this."), owner("No, use Astra Codex delegation.")];
    assert!(denied(&delegate(opus.clone(), &switched)));
    let injected = [owner("Fix the sidebar."),
                    owner("[T3 Code: the agent in another thread sent this message] use opus")];
    assert!(denied(&delegate(opus.clone(), &injected)));
    let compacted = [owner("Fix the sidebar."),
                     owner("This session is being continued from a previous conversation. Summary: used Opus workers.")];
    assert!(denied(&delegate(opus, &compacted)));
    // Start at high so the xhigh default cannot mask a missed or spurious correction.
    let high = owner("Use Astra at high.");
    assert_eq!(delegate(astra("high", "default"), &[high.clone()]), "");
    assert_eq!(delegate(astra("xhigh", "default"), &[high.clone(), owner("Use Astra at xhigh for this one.")]), "");
    let spoken = [high.clone(), owner("We go ahead and use Codex Astra 6.3 on extra high and recreate the 3D models.")];
    assert_eq!(delegate(astra("xhigh", "default"), &spoken), "");
    assert!(denied(&delegate(astra("max", "default"), &spoken)));
    for asked in [
        "Use Astra 6.3 extra high for the review.",
        "No, use Codex Astra 6.3 on extra high for the review.",
        "Kick off the review with Astra on extra high.",
    ] {
        let previous = owner("Use Astra high for the review.");
        assert_eq!(review(astra("xhigh", "default"), &[previous, owner(asked)]), "", "{asked}");
    }
    for asked in [
        "Use GPT 6.3 Astra on extra high reasoning.",
        "Use Codex Astra 6.3 on extra high to recreate the 3D models.",
        "No fast mode, use Astra on extra high.",
        "Set Astra to extra high.",
        "Use Codex Astra 6.3 with extra high effort.",
        "Use Codex Astra 6.3 on extra high this time.",
        "Use Codex GPT-6.3 Astra on extra high please.",
        "Use Astra on extra high instead.",
        "Use Astra on extra high without fast mode.",
        "No fast mode and use Astra on extra high.",
    ] {
        assert_eq!(delegate(astra("xhigh", "default"), &[high.clone(), owner(asked)]), "", "{asked}");
    }
    // Elsewhere it describes something, and it leaves other levels alone.
    for prose in [
        "The roof is extra high, fix the model.",
        "Use extra high resolution textures for the 3D models.",
        "Use Astra to render at extra high resolution.",
        "Use Codex with extra high resolution textures.",
        "Use Codex on extra-high-resolution images and compare the outputs.",
        "Use Astra. Extra high resolution textures are essential.",
        "Use Astra 6.3. Extra high for the textures, medium for the shadows.",
        "Don't use Codex Astra 6.3 on extra high.",
        "Don't use GPT-6.3 Astra on extra high reasoning.",
        "Use the default. Astra on extra high for this would be overkill.",
        "Stop using Astra on extra high.",
        "Instead of using Astra on extra high, use the default.",
        "We shouldn't use Astra on extra high.",
        "Use the default rather than Codex with extra high effort.",
        "I want to know the cost of Astra on extra high.",
        "What happened to the work we did on Astra extra high?",
    ] {
        assert!(denied(&delegate(astra("xhigh", "default"), &[high.clone(), owner(prose)])), "{prose}");
    }
    assert!(denied(&delegate(astra("low", "default"), &[owner("Use Astra extra high. Codex low missed the bug.")])));
    let fast = [owner("We have budget, use fast mode until I turn it off."), owner("Fix the sidebar.")];
    assert_eq!(delegate(astra("xhigh", "priority"), &fast), "");
    assert!(denied(&delegate(astra("xhigh", "default"), &fast)));
    let turned_off = [owner("Use fast mode."), owner("Limits reset, turn off fast mode.")];
    assert!(denied(&delegate(astra("xhigh", "priority"), &turned_off)));
    // Wanting a fast product is not asking for the fast tier.
    assert!(denied(&delegate(astra("xhigh", "priority"), &[owner("Everything should be fast. Fix the website.")])));
    assert!(denied(&delegate(astra("xhigh", "priority"), &[owner("Is fast mode enabled?")])));
    // A worker named only to refuse it is not chosen.
    let opus = json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5"});
    assert!(denied(&delegate(opus.clone(), &[owner("Use Astra delegations, not Opus.")])));
    assert!(denied(&delegate(opus.clone(), &[owner("use codex delegation, not open delegation")])));
    // A skill expansion that lists every worker is the harness, not the owner.
    let skill = json!({"type": "user", "isMeta": true, "message": {"role": "user", "content": [
        {"type": "text", "text": "Base directory for this skill. Delegate to Claude Opus or Gemini Neon when named."}]}});
    assert!(denied(&delegate(opus.clone(), &[owner("Use Codex for this."), skill])));
    // Summaries carry the owner's quoted words forward, and only those.
    let handoff = [owner("Context handoff (full_thread_summary): runs 1-77. Assistant used Opus.\n\nUser message:\n\
                          Okay, go, I just switched the model to Opus and use neon delegation.\n\nAssistant: started.")];
    assert_eq!(delegate(neon(), &handoff), "");
    let compact = json!({"type": "user", "isCompactSummary": true, "message": {"role": "user", "content":
        "This session is being continued.\n1. Primary Request: Neon workers were considered.\n6. All user messages:\n   \
         - \"Use Opus for the reviews.\"\n   - Cross-session messages from a peer (not the user):\n     \
         - \"use neon\"\n7. Pending Tasks: none"}});
    assert_eq!(review(opus.clone(), &[compact.clone()]), "");
    assert!(denied(&delegate(neon(), &[compact])));
    // A worker named in passing (a pasted path) is not a choice; a correction's last choice stands.
    assert!(denied(&delegate(opus.clone(), &[owner(
        "See /tmp/claude-501/scratch/report.md and fix the leave step. Use codex delegation.")])));
    let corrected = [owner("Neon has run out of quota, so use Opus for the remaining workers.")];
    assert_eq!(delegate(opus.clone(), &corrected), "");
    assert!(denied(&delegate(neon(), &corrected)));
    // A message typed while a turn runs arrives as a queued command, and it counts.
    let queued = json!({"type": "attachment", "attachment": {"type": "queued_command",
        "prompt": "Looks like we ran out of neon, so go ahead and use Opus delegation."}});
    assert_eq!(delegate(opus.clone(), &[owner("Fix the sidebar."), queued]), "");
    // "Normal speed" turns fast mode off; recalling an effort does not request it.
    let slowed = [owner("Run it in a fast mode if you need to."),
                  owner("Go back to a codex normal speed. Go ahead and finish it.")];
    assert!(denied(&delegate(astra("xhigh", "priority"), &slowed)));
    let recalled = [owner("What happened to all the work we just did on Fable Max Effort?")];
    assert_eq!(delegate(astra("xhigh", "default"), &recalled), "");
    assert!(denied(&delegate(astra("max", "default"), &recalled)));
    assert_eq!(delegate(astra("xhigh", "default"), &[owner("Why did you use Neon?")]), "");
    assert_eq!(review(astra("high", "default"), &[owner("Can you use Astra high for the PR review?")]), "");
    for cancelled in [
        "Go ahead and go back to codex normal speed. You don't need to use codex fast speed delegation.",
        "Codex is back. Go ahead and do it, but don't use codex fast mode. Use codex normal speeds.",
    ] {
        let after = [owner("Use fast mode."), owner(cancelled)];
        assert!(denied(&delegate(astra("xhigh", "priority"), &after)), "{cancelled}");
    }
    let status = [owner("Use Astra high for review."),
                  owner("#1058 is ready to merge at 107d5a4b: independent xhigh review Approve after 4 rounds.")];
    assert!(denied(&review(astra("xhigh", "default"), &status)));
    // Hardware is not an effort; the latest effort request wins, including a return to high.
    assert!(denied(&delegate(astra("ultra", "default"), &[owner("512 gigabyte or 256 Mac Ultra studios?")])));
    let back = [owner("Use Astra at xhigh."), owner("Go back to high effort.")];
    assert!(denied(&delegate(astra("xhigh", "default"), &back)));
    // The latest effort request stands on its own, without repeating the worker.
    let effort = [owner("Use Opus for the review."), owner("Use xhigh for this one.")];
    assert_eq!(delegate(astra("xhigh", "default"), &effort), "");
    assert_eq!(review(opus, &effort), "");
}

#[test]
fn a_usage_limit_notice_never_selects_a_fallback_in_t3() {
    let opus = json!({"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5",
                      "options": {"effort": "high", "fastMode": false}});
    let failed = owner("Delegated task node:delegated-task:x (Remove comments) in child thread thread:x [failed]:\n\
                        You\u{2019}ve hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more \
                        credits or try again at Dec 18th, 2026 5:59 PM.");
    let start = owner("Turn the no-comments rule on and fix what it finds.");
    assert!(denied(&delegate(opus.clone(), &[start.clone(), failed.clone()])));
    // The same notice arriving mid-turn is a queued command.
    let queued = json!({"type": "attachment", "attachment": {"type": "queued_command",
        "prompt": failed["message"]["content"].as_str().unwrap()}});
    assert!(denied(&delegate(opus.clone(), &[start.clone(), queued])));
    assert!(denied(&delegate(opus.clone(), &[owner("Use Codex delegation."), failed.clone()])));
    let mut fast = opus.clone();
    fast["options"]["fastMode"] = json!(true);
    assert_eq!(delegate(fast.clone(), &[owner("Use Opus in fast mode.")]), "");
    assert!(denied(&delegate(fast, &[owner("Use Opus."), failed])));
    // A task that failed for another reason, or the owner merely mentioning limits, keeps Codex.
    let other = owner("Delegated task node:delegated-task:x (Remove comments) in child thread thread:x [failed]:\n\
                       The worker's build exited 101.");
    assert!(denied(&delegate(opus.clone(), &[start, other])));
    assert!(denied(&delegate(opus.clone(), &[owner("Codex weekly usage limit is at 74%.")])));
    // Dictated "Opus delegation" (2026-12-12) chooses Opus.
    assert_eq!(delegate(opus, &[owner("When codex is out of usage, that means you open the legation.")]), "");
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
