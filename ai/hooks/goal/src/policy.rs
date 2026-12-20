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
//!
//! Every doubt lets the session continue: a missing message, an unreadable
//! transcript or an unexpected shape never triggers a message rule. Work left
//! only on this Mac is the rule in local_work.rs, which streams entries to the message
//! rule only when a proposal needs checking.

use serde_json::Value;
use std::collections::HashSet;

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

fn normalize(text: &str) -> String {
    text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'")
}

/// A line that starts with `marker`, ignoring list bullets and emphasis.
fn has_marker_line(message: &str, marker: &str) -> bool {
    message.lines().any(|line| {
        line.trim_start().trim_start_matches(['-', '*', '>', ' ', '_', '`']).to_lowercase().starts_with(marker)
    })
}

pub fn reports_block(message: &str) -> bool {
    has_marker_line(message, "blocked:")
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
    if reports_block(message) {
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

/// Only a proposed change needs the turn's instructions and tool results.
/// Keep the most recent instruction and the changing calls in this turn.
/// These affect the message rule alone, never ownership of local work.
#[derive(Default)]
pub struct Turn {
    prompted: bool,
    restricted: bool,
    changes: HashSet<String>,
}

impl Turn {
    pub fn for_message(message: &str) -> Option<Self> {
        (!has_marker_line(message, "no action:") && !reports_block(message) && proposes_change(message))
            .then(Self::default)
    }

    pub(crate) fn observe(&mut self, entry: &Value) {
        let prompt = prompt_text(entry);
        if prompt.is_some() {
            self.prompted = true;
            self.changes.clear();
        }
        if let Some(text) = prompt.or_else(|| queued_text(entry)).filter(|text| instruction(text)) {
            self.restricted = read_only(&text);
        }
        let Some(blocks) = entry["message"]["content"].as_array() else { return };
        for block in blocks {
            if entry["type"] == "user" && block["type"] == "tool_result" && flag(block, "is_error") {
                if let Some(id) = block["tool_use_id"].as_str() {
                    self.changes.remove(id);
                }
            } else if entry["type"] == "assistant" && block["type"] == "tool_use" {
                let name = block["name"].as_str().unwrap_or("");
                if CHANGE_TOOLS.contains(&name) || name.contains("publish")
                    || (name == "Bash" && block["input"]["command"].as_str().is_some_and(shell_changes))
                {
                    self.changes.insert(block["id"].as_str().unwrap_or("").to_owned());
                }
            }
        }
    }

    pub fn recommends_without_acting(&self) -> bool {
        self.prompted && !self.restricted && self.changes.is_empty()
    }
}

pub const RECOMMENDS_REASON: &str = "Owner policy: finish the work. You proposed a change but this turn \
changed nothing. If the owner reported a problem or asked why something is missing, deliver and verify the \
fix now. If the request was purely informational or limited to investigation, or the action needs an \
explicit purchase yes, add a line starting `No action:` with the reason.";
