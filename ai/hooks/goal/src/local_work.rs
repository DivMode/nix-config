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
//! * uncommitted files it wrote with an edit tool, or that changed in its
//!   checkout (or a repository it wrote to or committed in) after the session
//!   began: shell edits (`sed -i`, heredocs, formatters) leave no edit-tool
//!   record, so their modification time is the evidence;
//! * commits no origin branch contains, and whose content has not landed on
//!   origin's default branch, in a repository it wrote to, committed in, or
//!   left changed files in;
//! * everything in a worktree it created: a sub-agent's (the `Agent` result's
//!   `worktreePath`) or one it added with `git worktree add`.
//!
//! Nothing else blocks: files dirty before the session began (the owner's own
//! edits in a main checkout) or another session's commits in a shared
//! checkout. There is no escape line: the block holds until the work is
//! pushed. Claude Code still ends a turn after eight blocks in a row with no
//! tool call. Every doubt lets the session stop: no transcript, an unreadable
//! one, a read-only instruction, no `origin`, a git failure.

use crate::policy;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq)]
pub enum Client {
    Claude,
    Codex,
}

/// At most this many repositories are checked per stop: the hook has about
/// four seconds in all.
const MAX_TARGETS: usize = 12;

/// What the transcript says this session did.
#[derive(Default)]
struct Session {
    /// Files written by an edit tool call that succeeded.
    written: Vec<PathBuf>,
    /// Directories a history-writing git command ran in.
    history: Vec<PathBuf>,
    /// Worktrees the session created, itself or through sub-agents.
    worktrees: Vec<PathBuf>,
    read_only: bool,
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

/// Strip one layer of shell quotes from a word.
fn unquote(word: &str) -> &str {
    word.trim_matches(|c| c == '"' || c == '\'')
}

/// What one shell command did to history: the directories its history-writing
/// git commands ran in, following `cd` and `git -C`, and the worktrees its
/// `git worktree add` created.
fn shell_effects(command: &str, cwd: &Path, session: &mut Session) {
    let mut directory = cwd.to_path_buf();
    for run in policy::invocations(command) {
        let words: Vec<&str> = run.split_whitespace().collect();
        match words.as_slice() {
            ["cd", target, ..] => directory = directory.join(unquote(target)),
            [git, rest @ ..] if *git == "git" || git.ends_with("/git") => {
                let mut here = directory.clone();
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
                if policy::git_changes(&run) {
                    session.history.push(here.clone());
                }
                if rest.get(index..index + 2) == Some(&["worktree", "add"][..]) {
                    // The first operand after `add`, past options and the
                    // values of `-b`, `-B` and `--reason`.
                    let mut operands = rest[index + 2..].iter();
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
            }
            _ => {}
        }
    }
}

fn claude_session(transcript: &str, cwd: &Path) -> Option<Session> {
    let entries = policy::entries(transcript)?;
    let failed = policy::failed_calls(&entries);
    let mut session = Session { read_only: policy::read_only_turn(&entries), ..Session::default() };
    for entry in entries.iter().filter(|entry| !policy::flag(entry, "isSidechain")) {
        if let Some(path) = text_of(entry.get("toolUseResult").and_then(|r| r.get("worktreePath"))) {
            session.worktrees.push(PathBuf::from(path));
        }
        if entry.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(blocks) = entry.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else {
            continue;
        };
        let directory = text_of(entry.get("cwd")).map_or(cwd, Path::new);
        for block in blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use")) {
            if block.get("id").and_then(Value::as_str).is_some_and(|id| failed.contains(id)) {
                continue;
            }
            let input = block.get("input");
            let field = |key: &str| text_of(input.and_then(|i| i.get(key)));
            match block.get("name").and_then(Value::as_str).unwrap_or("") {
                "Edit" | "Write" | "MultiEdit" => session.written.extend(field("file_path").map(|p| directory.join(p))),
                "NotebookEdit" => session.written.extend(field("notebook_path").map(|p| directory.join(p))),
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
/// `UserMessage` items (measured from Codex 0.179 rollouts).
fn codex_session(transcript: &str, cwd: &Path) -> Option<Session> {
    let text = fs::read_to_string(transcript).ok()?;
    let mut session = Session::default();
    let mut latest_prompt = None;
    for line in text.lines().filter(|line| line.contains("\"item_completed\"")) {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(item) = entry
            .get("payload")
            .filter(|p| p.get("type").and_then(Value::as_str) == Some("item_completed"))
            .and_then(|p| p.get("item"))
        else {
            continue;
        };
        let completed = item.get("status").and_then(Value::as_str) == Some("completed");
        let directory = text_of(item.get("cwd")).map_or_else(|| cwd.to_path_buf(), codex_path);
        match item.get("type").and_then(Value::as_str).unwrap_or("") {
            "FileChange" if completed => {
                if let Some(changes) = item.get("changes").and_then(Value::as_object) {
                    session.written.extend(changes.keys().map(|path| directory.join(codex_path(path))));
                }
            }
            "CommandExecution" if completed && item.get("exit_code").and_then(Value::as_i64) == Some(0) => {
                if let Some(command) = codex_command(item) {
                    shell_effects(&command, &directory, &mut session);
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

fn check(target: &Target, since: Option<SystemTime>) -> Option<Finding> {
    let root = &target.root;
    if !git(root, &["remote"])?.lines().any(|name| name == "origin") {
        return None;
    }
    let status = git(root, &["status", "--porcelain=v1", "-z", "-uall"])?;
    let mut uncommitted = 0;
    let mut entries = status.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        if entry.len() < 4 {
            continue;
        }
        if entry[..2].contains(['R', 'C']) {
            entries.next();
        }
        // A nested repository, such as a sub-agent's worktree inside this
        // one, is checked as its own target.
        if entry.ends_with('/') {
            continue;
        }
        let path = root.join(&entry[3..]);
        let changed_since = || {
            let modified = fs::symlink_metadata(&path).and_then(|m| m.modified()).ok();
            matches!((since, modified), (Some(since), Some(modified)) if modified >= since)
        };
        if target.created || target.written.contains(&path) || changed_since() {
            uncommitted += 1;
        }
    }
    let mut unpushed = 0;
    if target.committed || target.created || uncommitted > 0 {
        unpushed = git(root, &["rev-list", "--count", "HEAD", "--not", "--remotes=origin"])?.parse::<u64>().ok()?;
        if unpushed > 0 && landed(root) {
            unpushed = 0;
        }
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
    if session.read_only {
        return None;
    }
    // The transcript is created when the session begins.
    let since = fs::metadata(transcript).and_then(|m| m.created()).ok();
    let targets = targets(&session, cwd);
    let findings: Vec<Finding> = std::thread::scope(|scope| {
        let checks: Vec<_> = targets.iter().map(|target| scope.spawn(move || check(target, since))).collect();
        checks.into_iter().filter_map(|check| check.join().ok().flatten()).collect()
    });
    if findings.is_empty() {
        return None;
    }
    block(&findings)
}
