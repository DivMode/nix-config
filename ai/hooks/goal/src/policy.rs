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
//!   one did so right after the owner wrote "Use Astra delegations". In T3
//!   reviews have their own default and a limit never selects a substitute.
//!
//! Every doubt lets the session continue: a missing message, an unreadable
//! transcript or an unexpected shape never blocks.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;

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

/// Ignore paths and URLs when looking for model names.
fn instruction_words(text: &str) -> Vec<String> {
    let kept: Vec<&str> = text.split_whitespace().filter(|token| !token.contains('/')).collect();
    // Count the product name as one word in both the selection and
    // negation windows ("use GPT-6.3 Astra", "not gpt-6.3-astra").
    words(&kept.join(" ")
        .replace("gpt-6.3-astra", "astra").replace("gpt-6.3 astra", "astra")
        .replace("gemini-4-neon", "neon").replace("gemini 4 neon", "neon"))
}

const SELECT_BEFORE: [&str; 8] = ["use", "using", "with", "through", "via", "to", "have", "ask"];
const SELECT_AFTER: [&str; 9] =
    ["delegation", "legation", "delegate", "worker", "workers", "subagent", "subagents", "sub", "agents"];

fn model_at(words: &[String], at: usize) -> Option<&'static str> {
    match words[at].as_str() {
        "opus" | "opes" | "claude" => Some("opus"),
        "sonnet" => Some("sonnet"),
        "fable" => Some("fable"),
        "haiku" => Some("haiku"),
        // Dictation of "Opus": "open delegation", "open's delegation", "open the legation".
        "open" | "opens" if words[at + 1..].iter().take(2).any(|w| matches!(w.as_str(), "delegation" | "legation")) => Some("opus"),
        "neon" | "gemini" | "antigravity" | "agy" => Some("neon"),
        "codex" | "astra" | "astro" | "astral" => Some("astra"),
        _ => None,
    }
}

/// The last model chosen in this clause ("use Opus", "Opus delegation",
/// "Neon workers"). A mention in passing does not choose a model.
fn selected_model(words: &[String]) -> Option<&'static str> {
    let mut selected = None;
    for (at, word) in words.iter().enumerate() {
        let next = |n: usize| words.get(at + n).map(String::as_str);
        let Some(model) = model_at(words, at) else { continue };
        let lead = &words[at.saturating_sub(3)..at];
        let before = lead.iter().any(|w| SELECT_BEFORE.contains(&w.as_str()))
            || (lead.last().is_some_and(|w| w == "on") && lead.iter().any(|w| w == "run"));
        // Require a worker noun directly after the name. A reference to
        // the Claude T3 delegation policy is not a request for Claude.
        let after = next(1).is_some_and(|w| SELECT_AFTER.contains(&w))
            && !matches!(next(2), Some("policy" | "guard"))
            || matches!(word.as_str(), "open" | "opens") && matches!(next(2), Some("delegation" | "legation"));
        if (before || after) && affirmed(words, at) {
            selected = Some(model);
        }
    }
    selected
}

const EFFORTS: [&str; 7] = ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
const MODELS: [&str; 8] = ["astra", "astro", "codex", "opus", "neon", "sonnet", "fable", "haiku"];
// Chosen, not recalled: "use … at xhigh", "go back to high effort", never
// "the work we did on Fable Max Effort".
const CHOOSE: [&str; 8] = ["use", "using", "at", "with", "set", "switch", "run", "to"];

/// The effort the owner asks for in one message, if any: a level next to
/// "effort"/"reasoning", or after "at"/a model name ("Astra high", "at
/// xhigh"); "xhigh" alone is unambiguous. "A Mac Ultra" asks for nothing.
/// Failing those, dictated "extra high" in a model's slot (`spoken_xhigh`).
fn selected_effort(text: &str, words: &[String]) -> Option<String> {
    let mut selected = None;
    for (at, word) in words.iter().enumerate() {
        if !EFFORTS.contains(&word.as_str()) {
            continue;
        }
        let previous = at.checked_sub(1).map(|p| words[p].as_str());
        let next = words.get(at + 1).map(String::as_str);
        let after_model = previous.is_some_and(|p| MODELS.contains(&p));
        let marked = word == "xhigh" || after_model
            || matches!(next, Some("effort" | "reasoning"))
            || matches!(previous, Some("at" | "effort" | "reasoning"));
        // The choosing word governs the level: right before it ("at xhigh",
        // "to high effort"), or right before the model it follows ("use 6.3
        // Astra high"). "At 107d5a4b: independent xhigh review" chooses nothing.
        let chosen = previous.is_some_and(|p| CHOOSE.contains(&p))
            || (after_model
                && words[at.saturating_sub(4)..at - 1].iter().any(|w| CHOOSE.contains(&w.as_str())));
        if marked && chosen && affirmed(words, at) {
            selected = Some(word.clone());
        }
    }
    selected.or_else(|| spoken_xhigh(text).then(|| "xhigh".to_string()))
}

/// Dictated "extra high" as a worker's effort: "use Codex Astra 6.3 on extra
/// high". Read on the text itself, punctuation kept, so "Use Astra. Extra
/// high resolution textures…" is not it. The words before must be exactly a
/// model name, an optional version and one optional "on", "at", "to" or
/// "with", with a choosing word in the three before the model name and no negation
/// earlier in its clause; the phrase must end the clause or lead into a word
/// such as "and", "for", "effort" or "please", so "Astra on extra high
/// resolution images" is not it either. Known gap: "on extra high and low
/// resolution images" passes, as "on extra high and recreate the models" must.
fn spoken_xhigh(text: &str) -> bool {
    const FOLLOW: [&str; 13] = [
        "and", "for", "to", "then", "effort", "reasoning", "this", "please", "now", "on", "instead", "with", "without",
    ];
    let text = normalize(text).replace('-', " ").replace('\n', " . ");
    text.match_indices("extra high").any(|(start, phrase)| {
        let after = &text[start + phrase.len()..];
        let rest = after.trim_start_matches(' ');
        let ends = !after.starts_with(|c: char| c.is_ascii_alphanumeric())
            && (rest.is_empty()
                || rest.starts_with(['.', ',', ';', '!', '?', '\n'])
                || FOLLOW.contains(&rest.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("")));
        let before: Vec<&str> = text[..start].split_whitespace().collect();
        let mut model = before.len();
        if model > 0 && matches!(before[model - 1], "on" | "at" | "to" | "with") {
            model -= 1;
        }
        // "6.3" is a version; "6.3." ends a sentence.
        while model > 0
            && !before[model - 1].ends_with('.')
            && before[model - 1].chars().all(|c| c.is_ascii_digit() || c == '.')
        {
            model -= 1;
        }
        let Some(model) = model.checked_sub(1).filter(|&m| MODELS.contains(&before[m])) else {
            return false;
        };
        // The model's clause starts after the last token that ends one, so
        // "Use the default. Astra on extra high…", "No, use Astra…" and "No
        // fast mode and use Astra…" read only their own clause. Bare words,
        // so "don't" reads as "don" "t". "Off" is left out: "kick off the
        // review with Astra on extra high".
        let clause = before[..model]
            .iter()
            .rposition(|t| t.ends_with(['.', ',', ';', ':', '!', '?']) || matches!(*t, "and" | "but"))
            .map_or(0, |p| p + 1);
        // The full model name: "Codex GPT 6.3 Astra".
        let name = (clause..=model)
            .rev()
            .take_while(|&i| MODELS.contains(&before[i]) || before[i] == "gpt" || before[i].chars().all(|c| c.is_ascii_digit() || c == '.'))
            .last()
            .unwrap_or(model);
        let lead = words(&before[name.saturating_sub(3).max(clause)..name].join(" "));
        let refused = words(&before[clause..model].join(" "))
            .iter()
            .any(|w| (w != "off" && NEGATIONS.contains(&w.as_str())) || matches!(w.as_str(), "shouldn" | "avoid"));
        ends && lead.iter().any(|w| CHOOSE.contains(&w.as_str())) && !refused
    })
}

/// "Fast mode" and "normal speed" concern the tier. "A fast website" does not.
fn fast_mode(words: &[String]) -> Option<bool> {
    words.windows(2).enumerate().rev().find_map(|(at, pair)| {
        if !matches!(pair[1].as_str(), "mode" | "modes" | "speed" | "speeds") {
            return None;
        }
        match pair[0].as_str() {
            "fast" => {
                let before = &words[..at];
                let after = &words[at + 2..];
                if before.iter().any(|w| NEGATIONS.contains(&w.as_str())) || after.first().is_some_and(|w| w == "off") {
                    return Some(false);
                }
                (before.iter().any(|w| matches!(w.as_str(), "use" | "enable" | "run" | "turn" | "switch" | "with"))
                    || after.first().is_some_and(|w| w == "on") || words.len() == 2).then_some(true)
            }
            "normal" | "lower" | "standard" | "regular" | "default" | "slower" | "slow" => Some(false),
            _ => None,
        }
    })
}

/// Bind a choice to its job ("for this review", "to implement", "review
/// with Astra"). A generic worker choice never selects the reviewer.
fn named_role(words: &[String]) -> Option<&'static str> {
    for (at, word) in words.iter().enumerate() {
        let role = match word.as_str() {
            "review" | "reviews" | "reviewer" | "reviewers" => "review",
            "implementation" | "implement" | "implementer" | "build" => "implementation",
            "research" | "researcher" => "research",
            "design" | "designer" => "design",
            "test" | "testing" | "tester" => "test",
            _ => continue,
        };
        // "For the PR review" and "for a security review" both qualify
        // the choice. Do not require a list of possible review subjects.
        let scoped = words[..at].iter().any(|w| matches!(w.as_str(), "for" | "as"));
        let before = words[..at].iter().rev().map(String::as_str)
            .find(|w| !matches!(*w, "the" | "a" | "an" | "this" | "final" | "fresh" | "independent" | "code" | "read" | "only"));
        let after = words.get(at + 1).map(String::as_str);
        if at == 0 || scoped || before == Some("to")
            || before.is_some_and(|w| MODELS.contains(&w) || EFFORTS.contains(&w))
            || matches!(after, Some("with" | "using" | "by"))
        {
            // In a design review or implementation review the first
            // noun describes the subject, not a separate assignment.
            return Some(match after {
                Some("review" | "reviews" | "reviewer" | "reviewers") => "review",
                _ => role,
            });
        }
    }
    None
}

/// "Review the fix" is a review, "review and fix" assigns work. A prohibition
/// covers its list ("do not edit, commit or push"), not a later instruction.
fn assigns_writes(sentence: &str) -> bool {
    let mut prohibited = false;
    for clause in sentence.split(',') {
        let tokens = words(clause);
        let mut command = true;
        for (at, token) in tokens.iter().map(String::as_str).enumerate() {
            if matches!(token, "but" | "then" | "now") {
                prohibited = false;
                command = true;
                continue;
            }
            prohibited |= NEGATIONS.contains(&token);
            if command && !prohibited {
                let changes = matches!(token, "implement" | "edit" | "write" | "modify" | "fix" | "patch" | "change"
                    | "update" | "add" | "delete" | "remove" | "apply" | "commit" | "push" | "merge" | "deploy");
                let make_edits = token == "make"
                    && matches!(tokens.get(at + 1).map(String::as_str), Some("changes" | "edits" | "fixes"));
                if changes || make_edits {
                    return true;
                }
            }
            command = matches!(token, "and" | "also" | "please" | "must" | "to" | "you" | "may" | "can" | "should");
        }
    }
    false
}

/// Require the assignment itself to open as a read-only review. A title
/// or a mention in the requirements cannot opt another task into this route.
fn review_assignment(task: &str) -> bool {
    let task = normalize(task.trim());
    let heading = task.lines().next().unwrap_or("").trim_start_matches("# assignment:").trim();
    let start = words(heading.trim_start_matches("independent "));
    if !start.iter().take(3).map(String::as_str).eq(["read", "only", "review"])
        && !(heading.starts_with("review ") && read_only(heading))
    {
        return false;
    }
    // A labelled requirement is context for one sentence. Longer excerpts
    // can be blockquoted. Never exempt the rest of the brief.
    let mut section = "";
    for line in task.lines().map(str::trim) {
        if line.starts_with('>') {
            section = "";
            continue;
        }
        for sentence in line.split(['.', ';', '!', '?']) {
            let text = sentence.trim_start_matches(['#', ' ', '-', '*']).trim();
            if text.is_empty() {
                continue;
            }
            if matches!(text.trim_end_matches(':'), "original requirement" | "original requirements" | "allowed write scope") {
                section = text.trim_end_matches(':');
                continue;
            }
            // A nested label ("Files: ...") is itself part of the scope.
            let (label, body) = if section == "allowed write scope" {
                (section, text)
            } else {
                text.split_once(':').unwrap_or((section, text))
            };
            section = "";
            if matches!(label, "original requirement" | "original requirements") {
                continue;
            }
            let body = body.trim();
            if label == "allowed write scope" && !matches!(body, "none" | "read-only" | "no writes" | "no edits")
            {
                return false;
            }
            if assigns_writes(label) || assigns_writes(body) {
                return false;
            }
        }
    }
    true
}

/// Availability and alternatives cannot set a model, effort or tier.
fn mentions_only(words: &[String]) -> bool {
    let mut models = (0..words.len()).rev().filter(|&at| model_at(words, at).is_some());
    let Some(at) = models.next() else {
        return false;
    };
    // A question can have a lead-in ("explain why it was using ...").
    if words[..at].iter().any(|w| w == "why") && words[..at].iter().any(|w| w == "using") {
        return true;
    }
    // Look for the subject of "have", not just an adverb. "Now have
    // Neon build" assigns work, while "we now have Neon workers" does not.
    let mut lead = words[..at].iter().rev().map(String::as_str).skip_while(|w| *w == "the");
    match lead.next() {
        Some("or") => models.next().is_some(),
        Some("to") => lead.next() == Some("access"),
        Some("have") => matches!(
            lead.find(|w| !matches!(*w, "also" | "already" | "now" | "still")),
            Some("we" | "i" | "they")
        ),
        _ => false,
    }
}

/// The most recent choice for each setting wins. Fast is session-wide
/// unless explicitly scoped. A generic model or effort is for workers.
fn route(role: &str, owner: &[String]) -> (&'static str, Option<String>, bool) {
    let mut model = if role == "review" { "neon" } else { "astra" };
    let mut effort = None;
    let mut fast = false;
    for message in owner {
        // Split independent choices without breaking version numbers (6.3).
        let text = normalize(message).replace(". ", "\n").replace(" and ", "\n").replace(" but ", "\n");
        let mut leading_role = None;
        let mut previous_choice = false;
        for clause in text.split_inclusive([',', ';', '!', '?', '\n']) {
            let mut words = instruction_words(clause);
            // A question about a choice is not a new instruction. Keep
            // requests such as "Can you use Opus for the review?".
            if mentions_only(&words) || matches!(words.first().map(String::as_str),
                Some("what" | "why" | "when" | "where" | "which" | "how" | "did" | "was" | "is" | "are"))
            {
                leading_role = None;
                previous_choice = false;
                continue;
            }
            let scope = named_role(&words).or(leading_role.take());
            // In "use Opus for implementation and Astra high for review"
            // the second model has its own explicit role but shares "use".
            if previous_choice && scope.is_some() && words.first().is_some_and(|w| MODELS.contains(&w.as_str()))
                && words[1..].iter().find(|w| !EFFORTS.contains(&w.as_str())).is_some_and(|w| w == "for")
            {
                words.insert(0, "use".to_string());
            }
            let choice = selected_model(&words);
            previous_choice = choice.is_some();
            // "For the review, use Opus" binds the next clause only.
            if clause.trim_start().starts_with("for ") && clause.ends_with(',') && choice.is_none() {
                leading_role = scope;
            }
            if scope.is_some_and(|named| named != role) {
                continue;
            }
            fast = fast_mode(&words).unwrap_or(fast);
            if scope.is_none() && role == "review" {
                continue;
            }
            model = choice.unwrap_or(model);
            effort = selected_effort(clause, &words).or(effort);
        }
    }
    (model, effort, fast)
}

const TARGET_REASON: &str = "Use the owner's explicit choice for this role. T3 defaults to \
codex gpt-6.3-astra (reasoningEffort xhigh, serviceTier default) for workers and antigravity gemini-4-neon \
(thought_level high) for read-only reviews. Fast requires an explicit request. No fallback on limits.";

pub fn delegation_denial(input: &Value, owner: &[String]) -> Option<&'static str> {
    let role = input["role"].as_str().unwrap_or("");
    match role {
        "review" if !input["task"].as_str().is_some_and(review_assignment) => {
            return Some("Start the review assignment with 'Independent read-only review' and assign no edits.");
        }
        "review" | "implementation" | "research" | "test" | "design" | "general" => {}
        _ => return Some("Set the delegation role explicitly."),
    }
    let (model, effort, fast) = route(role, owner);
    let target = &input["target"];
    let options = &target["options"];
    let valid = match model {
        "astra" => {
            let level = effort.as_deref().unwrap_or(if role == "review" { "high" } else { "xhigh" });
            let tier = if fast { "priority" } else { "default" };
            target["providerInstanceId"] == "codex" && target["model"] == "gpt-6.3-astra"
                && options == &json!({"reasoningEffort": level, "serviceTier": tier})
        }
        "neon" => {
            let level = effort.as_deref().unwrap_or("high");
            target["providerInstanceId"] == "antigravity" && target["model"] == "gemini-4-neon"
                && options == &json!({"thought_level": level})
        }
        family => {
            let name = target["model"].as_str().unwrap_or("");
            let matches_model = if family == "opus" { name == "claude-opus-5-5" }
                else { name.starts_with(&format!("claude-{family}-")) };
            target["providerInstanceId"] == "claudeAgent" && matches_model
                && (target.get("options").is_none() && effort.is_none() && !fast
                    || options == &json!({"effort": effort.as_deref().unwrap_or("high"), "fastMode": fast}))
        }
    };
    (!valid).then_some(TARGET_REASON)
}

/// Only the owner can change a route. Quota notifications are harness messages.
pub fn delegation_inputs(transcript: Option<&str>) -> Option<Vec<String>> {
    match transcript {
        None => Some(Vec::new()),
        Some(path) => entries(path).map(|entries| owner_messages(&entries)),
    }
}
