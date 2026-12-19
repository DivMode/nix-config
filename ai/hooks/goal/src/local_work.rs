//! Work a session would leave only on this Mac: the Stop rule behind the
//! owner's 2026-12-19 rule that work which is not on GitHub is not work, and
//! that leaving it local must not be possible.
//!
//! That morning an audit of the Mac found 112 unpushed branches, 258 dirty
//! worktrees and 8 stashes across about 40 repositories. The first version of
//! this rule (#444) counted unpushed commits in the session's cwd and blocked
//! once: at 09:37 UTC, after it was live, a Codex thread ended "The commit
//! remains local", since Codex had no Stop hook; dirty worktrees were never
//! checked; and Claude `Agent` worktrees under `<repo>/.claude/worktrees/`
//! (about 100 dirty items in one repository) were outside the parent's cwd.
//!
//! So, for Claude Code and Codex alike, every stop is blocked while the
//! session's own work is not on GitHub. Its own work is:
//!
//! * uncommitted files it wrote with an edit tool, or that changed while one
//!   of its own shell commands or sub-agents ran: shell edits (`sed -i`,
//!   heredocs, formatters, `rm`, `mv`) leave no edit-tool record, so a change
//!   time inside that command's window (from the transcript's timestamps,
//!   ending at the latest of its result, its completion notification and the
//!   TaskStop that stopped it) is the evidence; a sub-agent in its own
//!   worktree adds no window;
//! * commits no origin branch contains, and whose content has not landed on
//!   origin's default branch, in a repository it wrote to, committed in
//!   (`cd`, `git -C` and `env -C` followed, failed compound commands included),
//!   left changed files in, or committed to during one of its commands;
//! * everything in a worktree it created: a sub-agent's (`worktreePath` in the
//!   `Agent` result or the background agent's notification) or one it added
//!   with `git worktree add`.
//!
//! Nothing else blocks: files that changed outside the session's own commands
//! (the owner's edits, another session sharing the checkout, a session resumed
//! days later) or another session's commits. There is no escape line: the
//! block holds until the work is pushed. Claude Code still ends a turn after
//! eight blocks in a row with no tool call. Every doubt lets the session stop:
//! no transcript, an unreadable one, a read-only instruction from a session
//! that changed nothing, no `origin`, a git failure.

use crate::policy;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq)]
pub enum Client {
    Claude,
    Codex,
}

/// At most this many repositories are checked per stop: the hook has about
/// four seconds in all.
const MAX_TARGETS: usize = 12;

/// Slack around a command's recorded start and end: the transcript's clock
/// and the file system's are the same, but entries are written around, not
/// at, the moment the command runs.
const SLACK: Duration = Duration::from_secs(2);

/// Git subcommands that make local commits. Not `push`: pushing makes nothing
/// local, and a push elsewhere must not claim a shared checkout's commits.
const COMMITS: [&str; 6] = ["commit", "merge", "rebase", "cherry-pick", "revert", "am"];

/// Words that can precede a command in a shell list.
const SHELL_KEYWORDS: [&str; 10] = ["", "if", "then", "else", "elif", "do", "while", "until", "!", "time"];

/// What the transcript says this session did.
#[derive(Default)]
struct Session {
    /// Files written by an edit tool call that succeeded.
    written: Vec<PathBuf>,
    /// Directories a committing git command ran in.
    history: Vec<PathBuf>,
    /// Worktrees the session created, itself or through sub-agents.
    worktrees: Vec<PathBuf>,
    /// When its shell commands and foreground sub-agents ran.
    windows: Vec<(SystemTime, SystemTime)>,
    read_only: bool,
}

impl Session {
    fn changed_nothing(&self) -> bool {
        self.written.is_empty() && self.history.is_empty() && self.worktrees.is_empty()
    }
}

/// One worktree to check and how much of it is this session's.
struct Target {
    root: PathBuf,
    /// Files the session wrote here.
    written: HashSet<PathBuf>,
    /// The session created this worktree: all of it is the session's.
    created: bool,
    /// The session wrote or committed here, so unpushed commits are its own.
    committed: bool,
}

struct Finding {
    name: String,
    branch: String,
    created: bool,
    unpushed: u64,
    uncommitted: usize,
}

fn text_of(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// `2026-12-19T09:37:00.123Z` as a time, without a date library
/// (days-from-civil, Howard Hinnant).
fn parse_utc(text: &str) -> Option<SystemTime> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    let millis = text.get(19..).and_then(|rest| rest.strip_prefix('.')).map_or(0, |fraction| {
        let digits: String = fraction.chars().take_while(char::is_ascii_digit).take(3).collect();
        format!("{digits:0<3}").parse::<u64>().unwrap_or(0)
    });
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(seconds) + Duration::from_millis(millis))
}

/// Strip one layer of shell quotes from a word.
fn unquote(word: &str) -> &str {
    word.trim_matches(|c| c == '"' || c == '\'')
}

/// What one shell command did to history: the directories its committing git
/// commands ran in, following `cd`, `env -C` and `git -C`, and the worktrees
/// its `git worktree add` created. It is read whether or not the command
/// succeeded: `git commit … && git push` fails when only the push does.
fn shell_effects(command: &str, cwd: &Path, session: &mut Session) {
    let mut directory = cwd.to_path_buf();
    for run in policy::invocations(command) {
        let all: Vec<&str> = run.split_whitespace().map(|word| word.trim_start_matches(['(', '{'])).collect();
        // `if …; then git commit …; fi`, `for …; do …; done`, `! git …`
        let start = all.iter().position(|word| !SHELL_KEYWORDS.contains(word)).unwrap_or(all.len());
        let mut words: &[&str] = &all[start..];
        let mut here = directory.clone();
        if words.first() == Some(&"cd") {
            if let Some(target) = words.get(1) {
                directory = directory.join(unquote(target));
            }
            continue;
        }
        // `env [-i] [-u NAME] [-C DIR] [NAME=value]… command`
        if words.first() == Some(&"env") {
            words = &words[1..];
            while let Some(&word) = words.first() {
                match word {
                    "-C" | "--chdir" => {
                        here = here.join(unquote(words.get(1).copied().unwrap_or(".")));
                        words = words.get(2..).unwrap_or(&[]);
                    }
                    "-u" | "--unset" => words = words.get(2..).unwrap_or(&[]),
                    option if option.starts_with('-') || option.contains('=') => words = &words[1..],
                    _ => break,
                }
            }
        }
        let [git, rest @ ..] = words else {
            continue;
        };
        if *git != "git" && !git.ends_with("/git") {
            continue;
        }
        let mut index = 0;
        while index < rest.len() {
            match rest[index] {
                "-C" => {
                    here = here.join(unquote(rest.get(index + 1).copied().unwrap_or(".")));
                    index += 2;
                }
                "-c" | "--git-dir" | "--work-tree" => index += 2,
                option if option.starts_with('-') => index += 1,
                _ => break,
            }
        }
        match rest.get(index..) {
            Some([subcommand, ..]) if COMMITS.contains(subcommand) => session.history.push(here),
            Some(["worktree", "add", operands @ ..]) => {
                // The first operand, past options and the values of `-b`,
                // `-B` and `--reason`.
                let mut operands = operands.iter();
                while let Some(word) = operands.next() {
                    match *word {
                        "-b" | "-B" | "--reason" => {
                            operands.next();
                        }
                        option if option.starts_with('-') => {}
                        path => {
                            session.worktrees.push(here.join(unquote(path)));
                            break;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// The text between `<tag>` and `</tag>`, first occurrence.
fn tagged<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let rest = &text[text.find(&format!("<{tag}>"))? + tag.len() + 2..];
    Some(&rest[..rest.find(&format!("</{tag}>"))?])
}

/// A background task's completion, as Claude Code delivers it: a
/// `<task-notification>` naming the call (`<tool-use-id>`) and, for a
/// sub-agent in its own worktree, `<worktreePath>`.
struct Notification {
    at: Option<SystemTime>,
    call: Option<String>,
    worktree: Option<PathBuf>,
}

/// Notifications Claude Code itself queued: a queue operation's `content`, a
/// `queued_command` attachment's `prompt`, or a user entry's plain-text
/// content. Never tool output, which may quote another session's.
fn notifications(text: &str) -> Vec<Notification> {
    text.lines()
        .filter(|line| line.contains("<task-notification>"))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| !policy::flag(entry, "isSidechain"))
        .filter_map(|entry| {
            let body = match entry.get("type").and_then(Value::as_str)? {
                "queue-operation" => entry.get("content"),
                "attachment" => entry
                    .get("attachment")
                    .filter(|a| a.get("type").and_then(Value::as_str) == Some("queued_command"))
                    .and_then(|a| a.get("prompt")),
                "user" => entry.get("message").and_then(|m| m.get("content")),
                _ => None,
            }?
            .as_str()?;
            body.trim_start().starts_with("<task-notification>").then(|| Notification {
                at: text_of(entry.get("timestamp")).and_then(parse_utc),
                call: tagged(body, "tool-use-id").map(str::to_string),
                worktree: tagged(body, "worktreePath").filter(|p| p.starts_with('/')).map(PathBuf::from),
            })
        })
        .collect()
}

/// Record that a call was still running at `at`.
fn end_at(ended: &mut HashMap<String, SystemTime>, call: &str, at: SystemTime) {
    let end = ended.entry(call.to_string()).or_insert(at);
    *end = (*end).max(at);
}

fn claude_session(transcript: &str, cwd: &Path) -> Option<Session> {
    let text = fs::read_to_string(transcript).ok()?;
    let entries = policy::entries_in(&text);
    let failed = policy::failed_calls(&entries);
    let mut session = Session { read_only: policy::read_only_turn(&entries), ..Session::default() };
    let main: Vec<&Value> = entries.iter().filter(|entry| !policy::flag(entry, "isSidechain")).collect();
    // When each call ended: the latest of its result, its completion
    // notification (a background call, or a foreground one Claude Code moved
    // to the background) and the result of the TaskStop that stopped it. A
    // call with none of these has no window: while a background task still
    // runs, the stop waits for it before this rule is asked.
    let mut ended: HashMap<String, SystemTime> = HashMap::new();
    let mut first_notice: HashMap<String, SystemTime> = HashMap::new();
    for notification in notifications(&text) {
        session.worktrees.extend(notification.worktree);
        if let (Some(call), Some(at)) = (notification.call, notification.at) {
            let first = first_notice.entry(call).or_insert(at);
            *first = (*first).min(at);
        }
    }
    first_notice.iter().for_each(|(call, &at)| end_at(&mut ended, call, at));
    let mut task_call: HashMap<&str, &str> = HashMap::new();
    let mut stops: HashMap<&str, &str> = HashMap::new();
    for entry in &main {
        let at = text_of(entry.get("timestamp")).and_then(parse_utc);
        for block in entry.get("message").and_then(|m| m.get("content")).and_then(Value::as_array).into_iter().flatten() {
            if let (Some(call), Some(at)) = (block.get("tool_use_id").and_then(Value::as_str), at) {
                end_at(&mut ended, call, at);
                if let Some(task) = text_of(entry.get("toolUseResult").and_then(|r| r.get("backgroundTaskId"))) {
                    task_call.insert(task, call);
                }
            }
            if block.get("name").and_then(Value::as_str) == Some("TaskStop") {
                let input = block.get("input");
                if let (Some(stop), Some(task)) = (
                    block.get("id").and_then(Value::as_str),
                    text_of(input.and_then(|i| i.get("task_id")).or_else(|| input.and_then(|i| i.get("shell_id")))),
                ) {
                    stops.insert(stop, task);
                }
            }
        }
    }
    for (stop, task) in stops {
        if let (Some(&at), Some(call)) = (ended.get(stop), task_call.get(task)) {
            end_at(&mut ended, call, at);
        }
    }
    for entry in main {
        if let Some(path) = text_of(entry.get("toolUseResult").and_then(|r| r.get("worktreePath"))) {
            session.worktrees.push(PathBuf::from(path));
        }
        let at = text_of(entry.get("timestamp")).and_then(parse_utc);
        let Some(blocks) = entry.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else {
            continue;
        };
        if entry.get("type").and_then(Value::as_str) == Some("user") {
            continue;
        }
        let directory = text_of(entry.get("cwd")).map_or(cwd, Path::new);
        for block in blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use")) {
            let id = block.get("id").and_then(Value::as_str).unwrap_or("");
            let input = block.get("input");
            let field = |key: &str| text_of(input.and_then(|i| i.get(key)));
            let name = block.get("name").and_then(Value::as_str).unwrap_or("");
            // A sub-agent in its own worktree changes only that worktree,
            // which is checked whole; its time says nothing about this one.
            let isolated = field("isolation") == Some("worktree");
            if let (true, false, Some(start), Some(&end)) =
                (matches!(name, "Bash" | "Agent" | "Task"), isolated, at, ended.get(id))
            {
                session.windows.push((start, end));
            }
            match name {
                "Edit" | "Write" | "MultiEdit" if !failed.contains(id) => {
                    session.written.extend(field("file_path").map(|p| directory.join(p)));
                }
                "NotebookEdit" if !failed.contains(id) => {
                    session.written.extend(field("notebook_path").map(|p| directory.join(p)));
                }
                "Bash" => {
                    if let Some(command) = field("command") {
                        shell_effects(command, directory, &mut session);
                    }
                }
                _ => {}
            }
        }
    }
    Some(session)
}

/// A Codex command item's script: `["/bin/zsh", "-lc", "<script>"]` or a string.
fn codex_command(item: &Value) -> Option<String> {
    match item.get("command")? {
        Value::String(text) => Some(text.clone()),
        Value::Array(words) => {
            let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
            match words.as_slice() {
                [.., flag, script] if flag.starts_with('-') && flag.ends_with('c') => Some(script.to_string()),
                _ => Some(words.join(" ")),
            }
        }
        _ => None,
    }
}

/// Codex writes `cwd` as a file URL; percent-escapes are decoded.
fn codex_path(text: &str) -> PathBuf {
    let Some(rest) = text.strip_prefix("file://") else {
        return PathBuf::from(text);
    };
    let bytes = rest.as_bytes();
    let hex = |b: u8| (b as char).to_digit(16);
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if let (b'%', Some(&high), Some(&low)) = (bytes[i], bytes.get(i + 1), bytes.get(i + 2)) {
            if let (Some(high), Some(low)) = (hex(high), hex(low)) {
                out.push((high * 16 + low) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

/// A Codex rollout: completed `FileChange`, `CommandExecution` and
/// `UserMessage` items, with the payload's `started_at_ms`/`completed_at_ms`
/// (measured from Codex 0.179 rollouts).
fn codex_session(transcript: &str, cwd: &Path) -> Option<Session> {
    let text = fs::read_to_string(transcript).ok()?;
    let mut session = Session::default();
    let mut latest_prompt = None;
    for line in text.lines().filter(|line| line.contains("\"item_completed\"")) {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(payload) = entry.get("payload").filter(|p| p.get("type").and_then(Value::as_str) == Some("item_completed"))
        else {
            continue;
        };
        let Some(item) = payload.get("item") else {
            continue;
        };
        let directory = text_of(item.get("cwd")).map_or_else(|| cwd.to_path_buf(), codex_path);
        match item.get("type").and_then(Value::as_str).unwrap_or("") {
            "FileChange" if item.get("status").and_then(Value::as_str) == Some("completed") => {
                // A move is keyed by its old path, with the new one in
                // `move_path`.
                for (path, change) in item.get("changes").and_then(Value::as_object).into_iter().flatten() {
                    session.written.push(directory.join(codex_path(path)));
                    session.written.extend(text_of(change.get("move_path")).map(|to| directory.join(codex_path(to))));
                }
            }
            "CommandExecution" => {
                if let Some(command) = codex_command(item) {
                    shell_effects(&command, &directory, &mut session);
                }
                let millis = |key: &str| payload.get(key).and_then(Value::as_u64).map(|ms| UNIX_EPOCH + Duration::from_millis(ms));
                if let (Some(start), Some(end)) = (millis("started_at_ms"), millis("completed_at_ms")) {
                    session.windows.push((start, end));
                }
            }
            "UserMessage" => {
                let texts: Vec<&str> = item
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|block| block.get("text").and_then(Value::as_str))
                    .collect();
                let prompt = texts.join("\n");
                if policy::instruction(&prompt) {
                    latest_prompt = Some(prompt);
                }
            }
            _ => {}
        }
    }
    session.read_only = latest_prompt.is_some_and(|prompt| policy::read_only(&prompt));
    Some(session)
}

/// Remove `.` and `..` without touching the file system.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The path with its longest existing ancestor resolved, so `/tmp/x` and
/// `/private/tmp/x` compare equal even when `x` no longer exists.
fn resolved(path: &Path) -> PathBuf {
    let path = lexical(path);
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = fs::canonicalize(existing) {
            return rest.iter().rev().fold(real, |acc: PathBuf, part| acc.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                existing = parent;
            }
            _ => return path,
        }
    }
}

/// The worktree containing `path`: the nearest ancestor holding `.git`.
fn worktree_root(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|dir| dir.join(".git").exists()).map(Path::to_path_buf)
}

fn targets(session: &Session, cwd: &Path) -> Vec<Target> {
    let cwd = resolved(cwd);
    let mut targets: BTreeMap<PathBuf, Target> = BTreeMap::new();
    let mut add = |root: PathBuf, written: Option<PathBuf>, created: bool, committed: bool| {
        let target = targets.entry(root.clone()).or_insert_with(|| Target {
            root,
            written: HashSet::new(),
            created: false,
            committed: false,
        });
        target.written.extend(written);
        target.created |= created;
        target.committed |= committed;
    };
    if let Some(root) = worktree_root(&cwd) {
        add(root, None, false, false);
    }
    for path in &session.written {
        let path = resolved(path);
        if let Some(root) = worktree_root(&path) {
            add(root, Some(path), false, true);
        }
    }
    for dir in &session.history {
        if let Some(root) = worktree_root(&resolved(dir)) {
            add(root, None, false, true);
        }
    }
    for dir in &session.worktrees {
        let dir = resolved(dir);
        if dir.join(".git").is_file() {
            add(dir, None, true, true);
        }
    }
    // The session's own checkout first, then the worktrees it created.
    let mut targets: Vec<Target> = targets.into_values().collect();
    targets.sort_by_key(|t| (!cwd.starts_with(&t.root), !t.created));
    targets.truncate(MAX_TARGETS);
    targets
}

fn git_command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_LITERAL_PATHSPECS", "1");
    command
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = git_command(root).args(args).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim_end_matches('\n').to_string())
}

/// True when every path HEAD changed since it left origin's default branch
/// already has HEAD's content there: a squash merge whose branch was pruned.
fn landed(root: &Path) -> bool {
    let Some(default) = ["refs/remotes/origin/HEAD", "refs/remotes/origin/main", "refs/remotes/origin/master"]
        .into_iter()
        .find(|name| git(root, &["rev-parse", "--verify", "--quiet", name]).is_some())
    else {
        return false;
    };
    let Some(base) = git(root, &["merge-base", "HEAD", default]) else {
        return false;
    };
    let Some(changed) = git(root, &["diff", "--name-only", "-z", &base, "HEAD"]) else {
        return false;
    };
    let paths: Vec<&str> = changed.split('\0').filter(|p| !p.is_empty()).collect();
    if paths.is_empty() {
        return true;
    }
    let mut args = vec!["diff", "--quiet", default, "HEAD", "--"];
    args.extend(paths);
    git_command(root).args(&args).status().is_ok_and(|status| status.success())
}

/// When the file last changed, content (mtime) or name (ctime, which `mv`
/// sets); for a deleted file, when its nearest remaining directory last
/// changed (`git rm -r dir` removes the directory too).
fn changed_at(path: &Path) -> Option<SystemTime> {
    let metadata = path.ancestors().find_map(|p| fs::symlink_metadata(p).ok())?;
    let ctime = UNIX_EPOCH + Duration::new(metadata.ctime().try_into().ok()?, metadata.ctime_nsec().try_into().ok()?);
    Some(metadata.modified().ok()?.max(ctime))
}

fn check(target: &Target, windows: &[(SystemTime, SystemTime)]) -> Option<Finding> {
    let root = &target.root;
    if !git(root, &["remote"])?.lines().any(|name| name == "origin") {
        return None;
    }
    let status = git(root, &["status", "--porcelain=v1", "-z", "-uall"])?;
    let during_own_command =
        |at: SystemTime| windows.iter().any(|&(start, end)| at + SLACK >= start && at <= end + SLACK);
    let own = |path: &Path| target.written.contains(path) || changed_at(path).is_some_and(during_own_command);
    let mut uncommitted = 0;
    let mut entries = status.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        if entry.len() < 4 {
            continue;
        }
        // A rename or copy is followed by its original path.
        let original = if entry[..2].contains(['R', 'C']) { entries.next() } else { None };
        // A nested repository, such as a sub-agent's worktree inside this
        // one, is checked as its own target.
        if entry.ends_with('/') {
            continue;
        }
        if target.created || own(&root.join(&entry[3..])) || original.is_some_and(|o| own(&root.join(o))) {
            uncommitted += 1;
        }
    }
    // Commit times of the commits no origin branch has; an unborn HEAD has
    // none, which is not a doubt that drops the uncommitted files. A commit
    // made inside one of the session's commands is its own however it was
    // made (`bash commit.sh`, an alias, a recipe).
    let times: Vec<SystemTime> = git(root, &["log", "-n", "1000", "--format=%ct", "HEAD", "--not", "--remotes=origin"])
        .unwrap_or_default()
        .lines()
        .filter_map(|seconds| seconds.parse::<u64>().ok())
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds))
        .collect();
    let mine = target.committed || target.created || uncommitted > 0 || times.iter().any(|&at| during_own_command(at));
    let mut unpushed = if mine { times.len() as u64 } else { 0 };
    if unpushed > 0 && landed(root) {
        unpushed = 0;
    }
    if unpushed == 0 && uncommitted == 0 {
        return None;
    }
    let branch = git(root, &["branch", "--show-current"]).filter(|b| !b.is_empty()).unwrap_or_else(|| "detached HEAD".into());
    let name = root.file_name()?.to_string_lossy().into_owned();
    Some(Finding { name, branch, created: target.created, unpushed, uncommitted })
}

fn describe(finding: &Finding, limit: usize) -> String {
    let mut parts = Vec::new();
    if finding.unpushed > 0 {
        let plural = if finding.unpushed == 1 { "" } else { "s" };
        parts.push(format!("{} unpushed commit{plural}", finding.unpushed));
    }
    if finding.uncommitted > 0 {
        let plural = if finding.uncommitted == 1 { "" } else { "s" };
        parts.push(format!("{} uncommitted file{plural}", finding.uncommitted));
    }
    let kind = if finding.created { "worktree you created " } else { "" };
    format!(
        "{kind}{} ({}): {}",
        crate::clip(&finding.name, limit),
        crate::clip(&finding.branch, limit),
        parts.join(", ")
    )
}

fn block(findings: &[Finding]) -> Option<String> {
    for limit in [60, 30, 12] {
        for shown in (1..=findings.len()).rev() {
            let mut items: Vec<String> = findings[..shown].iter().map(|f| describe(f, limit)).collect();
            if shown < findings.len() {
                items.push(format!("and {} more", findings.len() - shown));
            }
            let reason = format!(
                "Your work is not on GitHub yet: {}. Commit it and push to a branch on origin (never \
                 directly to main; a WIP commit is fine when you stop to wait). Stopping stays blocked \
                 until it is pushed; if a push fails, fix the cause.",
                items.join("; ")
            );
            let line = json!({"decision": "block", "reason": reason}).to_string();
            if crate::forwarded_len(&line) <= crate::MAX_OUTPUT {
                return Some(line);
            }
        }
    }
    None
}

/// The block for a Stop event, or None to let the session stop.
pub fn line(event: &Value, client: Client) -> Option<String> {
    let cwd = Path::new(text_of(event.get("cwd"))?);
    let transcript = text_of(event.get("transcript_path"))?;
    let session = match client {
        Client::Claude => claude_session(transcript, cwd)?,
        Client::Codex => codex_session(transcript, cwd)?,
    };
    // A read-only instruction excuses only a session that changed nothing: an
    // implementation prompt that says "do not edit the generated files" does
    // not excuse the files it did edit.
    if session.read_only && session.changed_nothing() {
        return None;
    }
    let targets = targets(&session, cwd);
    let windows = &session.windows;
    let findings: Vec<Finding> = std::thread::scope(|scope| {
        let checks: Vec<_> = targets.iter().map(|target| scope.spawn(move || check(target, windows))).collect();
        checks.into_iter().filter_map(|check| check.join().ok().flatten()).collect()
    });
    if findings.is_empty() {
        return None;
    }
    block(&findings)
}
