//! The owner's working rules that prose alone did not hold, enforced on the
//! session's own output. Each rule exists because of a real repeat:
//!
//! * `asks_owner`: on 2026-12-11 a session ended by offering work instead of
//!   doing it, and the owner had to answer "No need to ask me next time";
//!   another ended "Unless you redirect me, I'll start on item 1" and never
//!   started. The instruction "act, then report; never ask" was in force.
//! * `recommends_without_acting`: on 2026-12-11 a session found a missing
//!   Stream Deck action, gave a workaround and stopped; on 2026-12-12 a session
//!   explained why merges did not deploy, wrote "My recommendation is to
//!   automate deployments" and ended having changed nothing. The rule "finish
//!   the work you investigate" had been added the day before (nix-config #413).
//! * `delegation_denial`: on 2026-12-11 sessions twice sent work to Opus when
//!   the owner's standing choice was Codex on GPT-6.3 Astra, and on 2026-12-12
//!   one did so right after the owner wrote "Use Astra delegations". The same
//!   day a Codex worker failed on its usage limit and the session stopped the
//!   piece instead of handing it to Opus: while a Codex usage-limit notice in
//!   any session names a reset still ahead, Opus is the worker without being
//!   named.
//!
//! Every doubt lets the session continue: a missing message, an unreadable
//! transcript or an unexpected shape never blocks.

use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};

/// User-role text the harness injects. It may start a turn, but it is not the
/// owner speaking, so it never chooses a worker, an effort or a limit.
const INJECTED: [&str; 9] = [
    "This session is being continued",
    "[T3 Code:",
    "Update on pull request",
    "Pull request #",
    "Delegated task",
    "Note: the T3",
    "Stop hook feedback",
    "Context handoff",
    "<",
];

/// Tools that change something or hand work to another agent.
const CHANGE_TOOLS: [&str; 16] = [
    "Edit",
    "Write",
    "MultiEdit",
    "NotebookEdit",
    "Agent",
    "Task",
    "SendMessage",
    "mcp__t3-code__delegate_task",
    "mcp__t3-code__t3_thread_send",
    "mcp__t3-code__t3_thread_launch",
    "mcp__t3-code__create_threads",
    "mcp__t3-code__pull_request_create",
    "mcp__t3-code__pull_request_merge",
    "mcp__t3-code__pull_request_update",
    "mcp__t3-code__schedule_task",
    "mcp__t3-code__t3_mcp_server_update",
];

/// How a shell command that changes a repository, a deployment or the machine
/// starts, once wrappers are removed. Only the start counts: `grep release:main`
/// reads, `bun run release:main` releases.
const CHANGE_COMMANDS: [&str; 13] = [
    "gh pr create",
    "gh pr merge",
    "gh pr edit",
    "gh pr ready",
    "bun run pr:merge",
    "bun run release:main",
    "bun run db:backup",
    "just pr",
    "sed -i",
    "perl -pi",
    "apply_patch",
    "nix-config-connect-item put",
    "scripts/rebuild.sh",
];

/// Git subcommands that write history or a remote. Not `tag`: agents list
/// tags (`git tag --sort=…`) far more than they make them.
const GIT_CHANGES: [&str; 7] = ["commit", "push", "merge", "rebase", "cherry-pick", "revert", "am"];

const NEGATIONS: [&str; 9] = ["not", "no", "don", "dont", "never", "stop", "instead", "without", "off"];

fn normalize(text: &str) -> String {
    text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'")
}

fn words(text: &str) -> Vec<String> {
    normalize(text).split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// A line that starts with `marker`, ignoring list bullets and emphasis.
fn has_marker_line(message: &str, marker: &str) -> bool {
    message.lines().any(|line| {
        line.trim_start().trim_start_matches(['-', '*', '>', ' ', '_', '`']).to_lowercase().starts_with(marker)
    })
}

/// The last two sentences of the last paragraph: how the message ends.
fn closing(message: &str) -> String {
    let text = normalize(message);
    let paragraph = text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).last().unwrap_or("").to_string();
    let sentences: Vec<&str> =
        paragraph.split_inclusive(['.', '!', '?', '\n']).map(str::trim).filter(|s| !s.is_empty()).collect();
    sentences[sentences.len().saturating_sub(2)..].join(" ")
}

/// True when the message ends by offering work, asking the owner to choose,
/// or deferring work to the owner's say-so, instead of doing it.
pub fn asks_owner(message: &str) -> bool {
    if has_marker_line(message, "blocked:") {
        return false;
    }
    let end = closing(message);
    const ASKS: [&str; 18] = [
        "want me to",
        "would you like me to",
        "would you like to",
        "do you want me to",
        "do you want to",
        "shall i ",
        "let me know if you",
        "let me know which",
        "let me know whether",
        "say the word",
        "your call",
        "your decision",
        "which would you prefer",
        "unless you redirect",
        "unless you say otherwise",
        "unless you object",
        "once you confirm",
        "if you approve",
    ];
    if ASKS.iter().any(|ask| end.contains(ask)) {
        return true;
    }
    let question = end.trim_end_matches(['*', '_', '`', ' ']).ends_with('?');
    // "i can" as words, not inside "api can".
    let spaced = format!(" {}", end.replace(',', " "));
    let offering = [" i can", " i could", " i'll", " i will", " i'd"].iter().any(|me| spaced.contains(me));
    (question && (spaced.contains(" should i ") || spaced.contains(" which option") || spaced.contains(" which one do you")))
        || (offering
            && ["if you want", "if you'd like", "if you would like", "if you prefer"].iter().any(|c| end.contains(c)))
}

pub const ASKS_REASON: &str = "Owner policy: act, then report; never offer work, ask the owner to choose, or \
wait for their say-so. Do it now, then report what you did. If only the owner's own body or device, or an \
explicit yes to a purchase, can unblock it, state that as a fact on a line starting `Blocked:` and end.";

fn proposes_change(message: &str) -> bool {
    let text = normalize(message);
    const PROPOSALS: [&str; 16] = [
        "never implemented",
        "not implemented",
        "workaround",
        "i recommend",
        "i'd recommend",
        "i would recommend",
        "my recommendation",
        "recommended fix",
        "i suggest",
        "i'd suggest",
        // Not "the fix is": status reports say "the fix is committed".
        "the fix is to",
        "the fix would be",
        "the right fix",
        "to fix this",
        "we should",
        "you should",
    ];
    PROPOSALS.iter().any(|proposal| text.contains(proposal))
}

fn flag(entry: &Value, key: &str) -> bool {
    entry.get(key).and_then(Value::as_bool) == Some(true)
}

/// One transcript entry's user-role text, when it is a prompt: not a tool
/// result, a skill or command expansion, a compaction summary or a sidechain.
fn prompt_text(entry: &Value) -> Option<String> {
    if entry.get("type")?.as_str()? != "user"
        || flag(entry, "isSidechain")
        || flag(entry, "isMeta")
        || flag(entry, "isCompactSummary")
    {
        return None;
    }
    match entry.get("message")?.get("content")? {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|block| block.get("text")?.as_str())
                .collect();
            (!texts.is_empty()).then(|| texts.join("\n"))
        }
        _ => None,
    }
}

fn injected(text: &str) -> bool {
    let text = text.trim_start();
    INJECTED.iter().any(|prefix| text.starts_with(prefix))
}

/// The transcript's user and assistant entries, oldest first; None when it
/// cannot be read.
fn entries(transcript: &str) -> Option<Vec<Value>> {
    let text = fs::read_to_string(transcript).ok()?;
    Some(
        text.lines()
            .filter(|line| {
                line.contains("\"type\":\"user\"")
                    || line.contains("\"type\":\"assistant\"")
                    || line.contains("\"queued_command\"")
            })
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect(),
    )
}

/// A message the owner typed while a turn was running: Claude Code delivers
/// it as an attachment, not a user entry ("we ran out of Neon, use Opus
/// delegation" arrived this way). It instructs, but it does not start a turn.
fn queued_text(entry: &Value) -> Option<String> {
    let attachment = entry.get("attachment")?;
    if entry.get("type")?.as_str()? != "attachment" || attachment.get("type")?.as_str()? != "queued_command" {
        return None;
    }
    Some(attachment.get("prompt")?.as_str()?.to_string())
}

/// The text of a user-role entry, whatever its flags.
fn raw_text(entry: &Value) -> Option<String> {
    match entry.get("message")?.get("content")? {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => Some(
            blocks.iter().filter_map(|block| block.get("text")?.as_str()).collect::<Vec<_>>().join("\n"),
        ),
        _ => None,
    }
}

/// The owner's own words carried inside a summary that replaced the earlier
/// conversation. A T3 handoff quotes each as "User message:\n<text>"; Claude
/// Code's compaction lists them, quoted, under "All user messages:". The
/// summary's own prose (which names every worker in passing) never counts.
fn carried_owner_messages(text: &str) -> Vec<String> {
    if text.starts_with("Context handoff") {
        return text
            .split("User message:\n")
            .skip(1)
            .map(|rest| rest.split("\n\n").next().unwrap_or("").trim().to_string())
            .filter(|message| !message.is_empty())
            .collect();
    }
    let Some((_, section)) = text.split_once("All user messages:") else {
        return Vec::new();
    };
    section
        .lines()
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with(|c: char| c.is_ascii_digit()))
        .filter(|line| line.len() - line.trim_start().len() <= 3)
        .filter_map(|line| line.trim_start().strip_prefix("- \""))
        .map(|quoted| quoted.split("\" (").next().unwrap_or(quoted).trim_end_matches('"').to_string())
        .collect()
}

/// What the owner typed, oldest first, including what summaries carried over.
fn owner_messages(entries: &[Value]) -> Vec<String> {
    let mut owner = Vec::new();
    for entry in entries {
        if let Some(text) = queued_text(entry).filter(|text| !injected(text)) {
            owner.push(text);
            continue;
        }
        if entry.get("type").and_then(Value::as_str) != Some("user") {
            continue;
        }
        let summary = flag(entry, "isCompactSummary")
            || raw_text(entry).is_some_and(|t| t.starts_with("Context handoff") || t.starts_with("This session is being continued"));
        if summary && !flag(entry, "isSidechain") {
            owner.extend(raw_text(entry).map(|t| carried_owner_messages(&t)).unwrap_or_default());
        } else if let Some(text) = prompt_text(entry).filter(|text| !injected(text)) {
            owner.push(text);
        }
    }
    owner
}

/// Ids of tool calls whose result was an error: a refused call changed nothing.
fn failed_calls(entries: &[Value]) -> HashSet<String> {
    entries
        .iter()
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("user"))
        .filter_map(|entry| entry.get("message")?.get("content")?.as_array())
        .flatten()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result") && flag(block, "is_error"))
        .filter_map(|block| Some(block.get("tool_use_id")?.as_str()?.to_string()))
        .collect()
}

/// The command each shell segment runs, with `membrake exec … --` and leading
/// `VAR=value` assignments removed.
fn invocations(command: &str) -> Vec<String> {
    command
        .split(['\n', ';', '|', '&', '(', ')'])
        .map(|segment| {
            let mut segment = segment.trim();
            if segment.starts_with("membrake exec") || segment.starts_with("cpu-lock run") {
                segment = segment.split_once(" -- ").map_or("", |(_, rest)| rest).trim();
            }
            let mut tokens = Vec::new();
            let mut words = segment.split_whitespace().skip_while(|t| t.contains('=') && !t.starts_with('-'));
            while let Some(token) = words.next() {
                // `bun run --cwd <dir> pr:merge` runs pr:merge.
                if token == "--cwd" {
                    words.next();
                } else if !token.starts_with("--cwd=") {
                    tokens.push(token);
                }
            }
            tokens.join(" ")
        })
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// A git invocation that writes history or a remote, past global options
/// such as `-C <dir>` and `-c key=value`.
fn git_changes(invocation: &str) -> bool {
    let mut tokens = invocation.split_whitespace();
    if !tokens.next().is_some_and(|first| first == "git" || first.ends_with("/git")) {
        return false;
    }
    while let Some(next) = tokens.next() {
        match next {
            "-C" | "-c" | "--git-dir" | "--work-tree" => {
                tokens.next();
            }
            option if option.starts_with('-') => {}
            subcommand => return GIT_CHANGES.contains(&subcommand),
        }
    }
    false
}

fn shell_changes(command: &str) -> bool {
    invocations(command).iter().any(|run| {
        git_changes(run)
            || CHANGE_COMMANDS.iter().any(|change| {
                run.starts_with(change)
                    || (*change == "scripts/rebuild.sh"
                        && run.split_whitespace().take(2).any(|t| t.ends_with("scripts/rebuild.sh")))
            })
    })
}

fn changes_something(entry: &Value, failed: &HashSet<String>) -> bool {
    if entry.get("type").and_then(Value::as_str) != Some("assistant") {
        return false;
    }
    let Some(blocks) = entry.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else {
        return false;
    };
    blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_use")).any(|block| {
        let id = block.get("id").and_then(Value::as_str).unwrap_or("");
        let name = block.get("name").and_then(Value::as_str).unwrap_or("");
        let command = block.get("input").and_then(|input| input.get("command")).and_then(Value::as_str).unwrap_or("");
        !failed.contains(id)
            && (CHANGE_TOOLS.contains(&name) || name.contains("publish") || (name == "Bash" && shell_changes(command)))
    })
}

fn read_only(prompt: &str) -> bool {
    let prompt = normalize(prompt);
    ["read-only", "read only", "investigate only", "do not edit", "don't change anything", "do not change anything"]
        .iter()
        .any(|limit| prompt.contains(limit))
}

/// A prompt that gives instructions: not a summary of earlier work and not a
/// status notification. Relayed assignments ("[T3 Code: …] Act as the review
/// sub-agent … read-only") count, since they set a delegated session's limits.
fn instruction(text: &str) -> bool {
    let text = text.trim_start();
    !["Context handoff", "This session is being continued", "Update on pull request", "Pull request #",
      "Delegated task", "Note: the T3", "Stop hook feedback", "<"]
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

/// True when the final message proposes a change and the turn that produced
/// it changed nothing, outside the read-only limit of the latest instruction.
pub fn recommends_without_acting(message: &str, transcript: &str) -> bool {
    if has_marker_line(message, "no action:") || has_marker_line(message, "blocked:") || !proposes_change(message) {
        return false;
    }
    let Some(entries) = entries(transcript) else {
        return false;
    };
    let Some(start) = entries.iter().rposition(|entry| prompt_text(entry).is_some()) else {
        return false;
    };
    let latest = entries
        .iter()
        .filter_map(|entry| prompt_text(entry).or_else(|| queued_text(entry)))
        .filter(|text| instruction(text))
        .last()
        .unwrap_or_default();
    if read_only(&latest) {
        return false;
    }
    let failed = failed_calls(&entries);
    !entries[start..].iter().any(|entry| changes_something(entry, &failed))
}

pub const RECOMMENDS_REASON: &str = "Owner policy: finish the work. You proposed a change but this turn \
changed nothing. If the owner reported a problem or asked why something is missing, deliver and verify the \
fix now. If the request was purely informational or limited to investigation, or the action needs an \
explicit purchase yes, add a line starting `No action:` with the reason.";

/// A mention is affirmative unless one of the three words before it negates
/// it ("not Opus", "instead of Opus", "no Opus").
fn affirmed(words: &[String], at: usize) -> bool {
    !words[at.saturating_sub(3)..at].iter().any(|w| NEGATIONS.contains(&w.as_str()))
}

/// The owner's words, without paths, URLs and the "No," interjection that
/// opens a correction ("No, use Astra" does not negate Astra).
fn instruction_words(text: &str) -> Vec<String> {
    let kept: Vec<&str> = text.split_whitespace().filter(|token| !token.contains('/')).collect();
    words(&normalize(&kept.join(" ")).replace("no, ", " ").replace("no. ", " "))
}

const SELECT_BEFORE: [&str; 9] = ["use", "using", "with", "through", "via", "to", "have", "ask", "on"];
const SELECT_AFTER: [&str; 9] =
    ["delegation", "legation", "delegate", "worker", "workers", "subagent", "subagents", "sub", "agents"];

/// The worker the owner selects in one message, if any: a name used as a
/// choice ("use Opus", "Opus delegation", "Neon workers"), not mentioned in
/// passing. When one message names several, the last choice stands ("Neon ran
/// out, use Opus").
fn selected_provider(text: &str) -> Option<&'static str> {
    let words = instruction_words(text);
    let mut selected = None;
    for (at, word) in words.iter().enumerate() {
        let next = |n: usize| words.get(at + n).map(String::as_str);
        // Dictation of "Opus": "open delegation", "open's delegation", "open the legation".
        let provider = match word.as_str() {
            "opus" | "opes" | "claude" | "sonnet" | "fable" | "haiku" => "claudeAgent",
            "open" | "opens" if [next(1), next(2)].iter().any(|w| matches!(w, Some("delegation" | "legation"))) => "claudeAgent",
            "neon" | "gemini" | "antigravity" | "agy" => "antigravity",
            "codex" | "astra" | "astro" | "astral" => "codex",
            _ => continue,
        };
        let before = words[at.saturating_sub(3)..at].iter().any(|w| SELECT_BEFORE.contains(&w.as_str()));
        let after = (1..=3).filter_map(next).any(|w| SELECT_AFTER.contains(&w));
        if (before || after) && affirmed(&words, at) {
            selected = Some(provider);
        }
    }
    selected
}

const EFFORTS: [&str; 7] = ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

/// The effort the owner asks for in one message, if any: a level next to
/// "effort"/"reasoning", or after "at"/a model name ("Astra high", "at
/// xhigh"); "xhigh" alone is unambiguous. "A Mac Ultra" asks for nothing.
fn selected_effort(text: &str) -> Option<String> {
    let words = instruction_words(text);
    let mut selected = None;
    for (at, word) in words.iter().enumerate() {
        if !EFFORTS.contains(&word.as_str()) {
            continue;
        }
        let previous = at.checked_sub(1).map(|p| words[p].as_str());
        let next = words.get(at + 1).map(String::as_str);
        let marked = word == "xhigh"
            || matches!(next, Some("effort" | "reasoning"))
            || matches!(previous, Some("at" | "effort" | "reasoning" | "astra" | "astro" | "codex" | "opus"));
        // Chosen, not recalled: "use … at xhigh", "go back to high effort",
        // never "the work we did on Fable Max Effort".
        // The choosing word governs the level: right before it ("at xhigh",
        // "to high effort"), or right before the model it follows ("use 6.3
        // Astra high"). "At 107d5a4b: independent xhigh review" chooses nothing.
        const CHOOSE: [&str; 8] = ["use", "using", "at", "with", "set", "switch", "run", "to"];
        let chosen = previous.is_some_and(|p| CHOOSE.contains(&p))
            || (matches!(previous, Some("astra" | "astro" | "codex" | "opus"))
                && words[at.saturating_sub(4)..at - 1].iter().any(|w| CHOOSE.contains(&w.as_str())));
        if marked && chosen && affirmed(&words, at) {
            selected = Some(word.clone());
        }
    }
    selected
}

/// The owner's latest word on fast mode: Some(true) asks for it, Some(false)
/// turns it off, None when they never mentioned it.
fn fast_mode(owner: &[String]) -> Option<bool> {
    owner.iter().rev().find_map(|text| {
        // "fast mode" itself: "a fast website" says nothing about the tier.
        // "normal speed(s)", "lower speed" and the like turn it off; so does
        // a negation anywhere earlier in the clause ("don't need to use codex
        // fast speed"). Within one message the last word on it stands.
        text.split(['.', ',', ';', '!', '?', '\n'])
            .flat_map(|clause| {
                let words = instruction_words(clause);
                (0..words.len().saturating_sub(1))
                    .filter_map(|at| match (words[at].as_str(), words[at + 1].as_str()) {
                        ("fast", "mode" | "modes" | "speed" | "speeds") => {
                            let negated = words[..at].iter().any(|w| NEGATIONS.contains(&w.as_str()));
                            let after_off = words.get(at + 2).is_some_and(|w| w == "off");
                            Some(!negated && !after_off)
                        }
                        (
                            "normal" | "lower" | "standard" | "regular" | "default" | "slower" | "slow",
                            "speed" | "speeds" | "mode" | "modes",
                        ) => Some(false),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .last()
    })
}

pub const PROVIDER_REASON: &str = "Owner policy: delegate to Codex unless the owner's latest instruction \
choosing a worker asks for another one, or Codex is out of usage (then use \
Opus: providerInstanceId \"claudeAgent\", model \"claude-opus-5-5\"). Use target {providerInstanceId: \"codex\", \
model: \"gpt-6.3-astra\", options: {reasoningEffort: \"high\", serviceTier: \"default\"}}.";

/// The denial for a delegation that ignores the owner's choice, or None.
/// `owner` holds what the owner typed, oldest first; `codex_out` says Codex is
/// out of usage (see main.rs), which makes Opus the worker.
pub fn delegation_denial(input: &Value, owner: &[String], codex_out: bool) -> Option<&'static str> {
    let target = input.get("target");
    let field = |key: &str| target.and_then(|t| t.get(key)).and_then(Value::as_str);
    let option = |key: &str| target.and_then(|t| t.get("options")).and_then(|o| o.get(key));
    // A missing provider inherits the parent's, and this hook runs in Claude.
    let provider = field("providerInstanceId").unwrap_or("claudeAgent");

    let chosen = owner.iter().rev().find_map(|text| selected_provider(text));
    let fallback = codex_out && provider == "claudeAgent" && chosen.is_none_or(|c| c == "codex");
    if provider != "codex" && chosen != Some(provider) && !fallback {
        return Some(PROVIDER_REASON);
    }
    if provider == "codex" {
        if field("model") != Some("gpt-6.3-astra") {
            return Some("Owner policy: Codex workers run only gpt-6.3-astra. Set target.model to \"gpt-6.3-astra\".");
        }
        let effort = option("reasoningEffort").and_then(Value::as_str).unwrap_or("");
        // The owner's latest effort request stands on its own.
        let asked = owner.iter().rev().find_map(|text| selected_effort(text));
        if !(effort == "medium" || effort == "high" || asked.as_deref() == Some(effort)) {
            return Some(
                "Owner policy: set target.options.reasoningEffort to \"high\" (or \"medium\" for simple, \
                 well-specified, low-risk work); other efforts only when the owner asks for them.",
            );
        }
    }
    let fast = option("serviceTier").and_then(Value::as_str) == Some("priority")
        || option("fastMode").and_then(Value::as_bool) == Some(true);
    if fast && fast_mode(owner) != Some(true) {
        return Some(
            "Owner policy: fast mode is off unless the owner's latest word on fast mode asks for it. Set \
             serviceTier \"default\" (Codex) or fastMode false (Claude).",
        );
    }
    None
}

/// A Codex usage-limit notice and when the session received it (Unix seconds).
pub struct Notice {
    pub text: String,
    pub at: Option<i64>,
}

/// T3 Code reports a delegated task that ended on its provider's limit as
/// "Delegated task … [failed]:\nYou've hit your usage limit. …" (2026-12-12).
/// Only that shape counts: a finished child's report arrives as "Delegated
/// task … [completed]:\n…" and may quote a notice, and another agent's message
/// starts "[T3 Code:".
fn is_usage_limit_notice(text: &str) -> bool {
    let Some((first, rest)) = text.split_once('\n') else { return false };
    first.starts_with("Delegated task")
        && first.trim_end().ends_with("[failed]:")
        && (rest.starts_with("You\u{2019}ve hit your usage limit") || rest.starts_with("You've hit your usage limit"))
}

/// Unix seconds of a transcript timestamp such as "2026-12-13T05:30:25.453Z".
fn iso_seconds(text: &str) -> Option<i64> {
    let part = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let days = days_from_civil(part(0..4)?, part(5..7)?, part(8..10)?);
    Some(days * 86_400 + part(11..13)? * 3600 + part(14..16)? * 60 + part(17..19)?)
}

/// This session's usage-limit notices. A notice that lands mid-turn is a
/// queued command, not a user entry (2026-12-12). Only lines that carry the
/// notice's words are parsed, a line at a time: transcripts reach 186 MB and
/// this runs on every stop.
pub fn usage_limit_notices(transcript: &str) -> Vec<Notice> {
    let Ok(file) = fs::File::open(transcript) else { return Vec::new() };
    BufReader::new(file)
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|line| String::from_utf8(line).ok())
        .filter(|line| line.contains("hit your usage limit"))
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .filter_map(|entry| {
            let text = prompt_text(&entry).or_else(|| queued_text(&entry))?;
            let at = entry.get("timestamp").and_then(Value::as_str).and_then(iso_seconds);
            is_usage_limit_notice(&text).then_some(Notice { text, at })
        })
        .collect()
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Days since 1970-01-01 of a civil date (Howard Hinnant's days_from_civil).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Seconds after midnight of "5:59" and "PM." (12 AM is 0:00, 12 PM is noon).
fn clock_seconds(clock: &str, meridiem: &str) -> Option<i64> {
    let (hour, minute) = clock.split_once(':')?;
    let (hour, minute): (i64, i64) = (hour.parse().ok()?, minute.parse().ok()?);
    Some((hour % 12 + if meridiem.starts_with("PM") { 12 } else { 0 }) * 3600 + minute * 60)
}

/// Codex's shortest limit window: "or try again later." names no time.
const LATER_WINDOW: i64 = 5 * 3600;

/// When the quota a notice names returns, in Unix seconds. Codex renders the
/// time in local time (`offset`, seconds east of UTC) in one of three forms
/// found in its binary: "at Dec 18th, 2026 5:59 PM.", the same-day "at 3:12
/// PM." (the next such time after the notice) and "later".
pub fn quota_reset(notice: &Notice, offset: i64) -> Option<i64> {
    // Only the notice's own line: T3 can append the worker's last message,
    // and Codex writes "Try again" after its plain limit message.
    let line = notice.text.lines().nth(1)?;
    let rest = line.get(line.to_ascii_lowercase().find("try again ")? + "try again ".len()..)?;
    if rest.starts_with("later") {
        return Some(notice.at? + LATER_WINDOW);
    }
    let words: Vec<&str> = rest.strip_prefix("at ")?.split_whitespace().take(5).collect();
    match words.as_slice() {
        [clock, meridiem, ..] if clock.contains(':') => {
            let at = notice.at?;
            let reset = (at + offset).div_euclid(86_400) * 86_400 + clock_seconds(clock, meridiem)? - offset;
            Some(if reset <= at { reset + 86_400 } else { reset })
        }
        [month, day, year, clock, meridiem] => {
            let month = MONTHS.iter().position(|name| month.starts_with(name))? as i64 + 1;
            let day: i64 = day.trim_end_matches(',').trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse().ok()?;
            let year: i64 = year.trim_end_matches(',').parse().ok()?;
            Some(days_from_civil(year, month, day) * 86_400 + clock_seconds(clock, meridiem)? - offset)
        }
        _ => None,
    }
}

/// The owner's messages from a transcript, oldest first: empty when there is
/// no transcript, None when one was named but cannot be read.
pub fn owner_messages_from(transcript: Option<&str>) -> Option<Vec<String>> {
    match transcript {
        None => Some(Vec::new()),
        Some(path) => entries(path).map(|entries| owner_messages(&entries)),
    }
}
