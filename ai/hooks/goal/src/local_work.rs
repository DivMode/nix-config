//! Both clients check the session's work on every Stop. Evidence comes from
//! successful edits, commit summaries and branches and worktrees the session
//! created. Neither a timestamp nor an unrelated local HEAD proves ownership.
//!
//! Shell writes have no file list. PreToolUse records each worktree's dirty
//! paths and content hashes once, before first contact. Only differences
//! from that baseline in a checkout the shell could write count at Stop.
//! This assumes one writer per worktree. Concurrent writers in the same
//! checkout cannot be separated by comparing files. Give each worker its
//! own worktree. A session without a baseline still has its explicit edits,
//! commits, branches and worktrees checked.
//!
//! Only commits missing from remote-tracking refs need a PR head lookup.
//! No objects are fetched, even in partial clones.

use crate::policy;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Client {
    Claude,
    Codex,
}

#[derive(Default)]
struct Target {
    written: HashSet<PathBuf>,
    commits: BTreeMap<String, String>, // abbreviated object ID -> branch in the summary
    branches: BTreeSet<String>,
    created: bool,
    shell: bool,
}

#[derive(Default)]
struct Session {
    targets: BTreeMap<PathBuf, Target>,
    // Resolve each distinct command cwd only once on a long transcript.
    roots: HashMap<PathBuf, Option<PathBuf>>,
}

impl Session {
    fn target(&mut self, dir: &Path) -> Option<&mut Target> {
        let root = self.roots.entry(dir.to_path_buf()).or_insert_with(|| worktree_root(&resolved(dir)));
        Some(self.targets.entry(root.as_ref()?.clone()).or_default())
    }

    fn edit(&mut self, path: &Path) {
        // Resolve the parent only. A symlink is itself the edited path.
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
            if let Some(target) = self.target(parent) {
                target.written.insert(resolved(parent).join(name));
            }
        }
    }

    fn worktree(&mut self, dir: &Path, branch: Option<&str>, parent: &Path) {
        let dir = resolved(dir);
        let target = if dir.join(".git").is_file() {
            let target = self.targets.entry(dir).or_default();
            target.created = true;
            Some(target)
        } else {
            // Removing a linked checkout leaves its branch in the repository.
            self.target(parent)
        };
        if let (Some(target), Some(branch)) = (target, branch) {
            target.branches.insert(branch.to_owned());
        }
    }
}

struct Finding {
    name: String,
    branch: String,
    created: bool,
    unpushed: u64,
    verification_error: Option<&'static str>,
    uncommitted: usize,
}

fn text_of(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// Git prints "[branch abc1234] subject", including on stdout before
/// a subsequent push fails. Root commits include "(root-commit)".
fn commit_summary(line: &str) -> Option<(&str, &str)> {
    let (summary, _) = line.trim_start().strip_prefix('[')?.split_once("] ")?;
    let (branch, sha) = summary.rsplit_once(' ')?;
    if !(4..=64).contains(&sha.len()) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((sha, branch.strip_suffix(" (root-commit)").unwrap_or(branch)))
}

/// Words that can precede a command in a shell list.
const SHELL_KEYWORDS: [&str; 10] = ["", "if", "then", "else", "elif", "do", "while", "until", "!", "time"];

/// Group quoted path arguments such as git -C "my repo".
fn words(mut command: &str) -> Vec<&str> {
    let mut words = Vec::new();
    while !command.is_empty() {
        command = command.trim_start();
        if let Some(quote @ ('\'' | '"')) = command.chars().next() {
            if let Some((word, rest)) = command[1..].split_once(quote) {
                words.push(word);
                command = rest;
                continue;
            }
        }
        let (word, rest) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
        words.push(word);
        command = rest;
    }
    words
}

fn shell_effects(command: &str, cwd: &Path, output: &str, success: bool, session: &mut Session) {
    session.target(cwd);
    let mut directory = cwd.to_path_buf();
    let mut summaries = output.lines().filter_map(commit_summary);
    for run in policy::invocations(command) {
        let all = words(&run);
        // `if …; then git commit …; fi`, `for …; do …; done`, `! git …`
        let start = all.iter().position(|word| !SHELL_KEYWORDS.contains(word)).unwrap_or(all.len());
        let mut words: &[&str] = &all[start..];
        let mut here = directory.clone();
        if words.first() == Some(&"cd") {
            if let Some(target) = words.get(1) {
                directory = directory.join(target);
                session.target(&directory);
            }
            continue;
        }
        // `env [-i] [-u NAME] [-C DIR] [NAME=value]… command`
        if words.first() == Some(&"env") {
            words = &words[1..];
            while let Some(&word) = words.first() {
                match word {
                    "-C" | "--chdir" => {
                        here = here.join(words.get(1).copied().unwrap_or("."));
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
            if let Some(target) = session.target(&here) {
                target.shell = true;
            }
            continue;
        }
        let mut index = 0;
        while index < rest.len() {
            match rest[index] {
                "-C" => {
                    here = here.join(rest.get(index + 1).copied().unwrap_or("."));
                    session.target(&here);
                    index += 2;
                }
                option if option.starts_with("-C") => {
                    here = here.join(&option[2..]);
                    session.target(&here);
                    index += 1;
                }
                "-c" | "--git-dir" | "--work-tree" => index += 2,
                option if option.starts_with('-') => index += 1,
                _ => break,
            }
        }
        let Some(args) = rest.get(index..) else { continue };
        // A plain Git inspection cannot have produced a file change.
        let inspection = matches!(args, ["diff" | "status" | "log" | "show" | "rev-parse", ..])
            && !run.contains('>')
            && !args.iter().any(|a| a.starts_with("--output"));
        let branch = |flag| args.windows(2).find(|pair| pair[0] == flag).map(|pair| pair[1]);
        if let Some(target) = session.target(&here) {
            target.shell |= !inspection;
            match args {
                ["commit", ..] => {
                    if let Some((sha, name)) = summaries.next() {
                        target.commits.insert(sha.into(), name.into());
                    }
                }
                [op @ ("switch" | "checkout"), ..] => {
                    if let Some(name) = branch(if *op == "switch" { "-c" } else { "-b" }) {
                        if success || output.contains(&format!("Switched to a new branch '{name}'")) {
                            target.branches.insert(name.into());
                        }
                    }
                }
                _ => {}
            }
        }
        if let ["worktree", "add", operands @ ..] = args {
            let mut operands = operands.iter();
            while let Some(word) = operands.next() {
                match *word {
                    "-b" | "-B" | "--reason" => {
                        operands.next();
                    }
                    option if option.starts_with('-') => {}
                    path => {
                        // Git can print "Preparing worktree" before failing on
                        // an existing branch or path. Require completion.
                        if success
                            || (output.contains("Preparing worktree")
                                && output.lines().any(|line| line.starts_with("HEAD is now at ")))
                        {
                            session.worktree(&here.join(path), branch("-b"), &here);
                        }
                        break;
                    }
                }
            }
        }
    }
}

/// The text between `<tag>` and `</tag>`, first occurrence.
fn tagged<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let rest = &text[text.find(&format!("<{tag}>"))? + tag.len() + 2..];
    Some(&rest[..rest.find(&format!("</{tag}>"))?])
}

/// Only actual agent results and queued notifications may claim a worktree.
/// A tool result quoting another session's transcript is not a notification.
fn agent_result(entry: &Value, cwd: &Path, session: &mut Session) {
    if let Some(result) = entry.get("toolUseResult") {
        if let Some(path) = text_of(result.get("worktreePath")) {
            session.worktree(&cwd.join(path), text_of(result.get("worktreeBranch")), cwd);
        }
    }
    let body = match text_of(entry.get("type")) {
        Some("queue-operation") => text_of(entry.get("content")),
        Some("attachment") if entry["attachment"]["type"] == "queued_command" => {
            text_of(entry["attachment"].get("prompt"))
        }
        Some("user") => text_of(entry["message"].get("content")),
        _ => None,
    };
    if let Some(body) = body.filter(|text| text.trim_start().starts_with("<task-notification>")) {
        if let Some(path) = tagged(body, "worktreePath").filter(|path| path.starts_with('/')) {
            session.worktree(Path::new(path), tagged(body, "worktreeBranch"), cwd);
        }
    }
}

struct Call {
    cwd: PathBuf,
    name: String,
    input: Value,
}

fn claude_entry(entry: &Value, cwd: &Path, pending: &mut HashMap<String, Call>, session: &mut Session) {
    if policy::flag(entry, "isSidechain") {
        return;
    }
    let dir = text_of(entry.get("cwd")).map_or(cwd, Path::new);
    agent_result(entry, dir, session);
    let Some(blocks) = entry["message"]["content"].as_array() else { return };
    for block in blocks {
        match (text_of(entry.get("type")), text_of(block.get("type"))) {
            (Some("assistant"), Some("tool_use")) => {
                let (Some(name), Some(id)) = (text_of(block.get("name")), text_of(block.get("id"))) else { continue };
                if matches!(name, "Bash" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit") {
                    pending.insert(
                        id.to_owned(),
                        Call { cwd: dir.to_path_buf(), name: name.to_owned(), input: block["input"].clone() },
                    );
                }
            }
            (Some("user"), Some("tool_result")) => {
                let Some(id) = text_of(block.get("tool_use_id")) else { continue };
                let Some(call) = pending.remove(id) else { continue };
                let success = !policy::flag(block, "is_error");
                if call.name == "Bash" {
                    if let Some(command) = text_of(call.input.get("command")) {
                        let output = text_of(block.get("content"))
                            .or_else(|| text_of(entry["toolUseResult"].get("stdout")))
                            .unwrap_or("");
                        shell_effects(command, &call.cwd, output, success, session);
                    }
                } else if success {
                    edit_paths(&call.input, &call.cwd, session);
                }
            }
            _ => {}
        }
    }
}

fn edit_paths(input: &Value, cwd: &Path, session: &mut Session) {
    for key in ["file_path", "notebook_path"] {
        if let Some(path) = text_of(input.get(key)) {
            session.edit(&cwd.join(path));
        }
    }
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

fn codex_entry(entry: &Value, cwd: &Path, session: &mut Session) {
    let payload = &entry["payload"];
    if payload["type"] != "item_completed" {
        return;
    }
    let item = &payload["item"];
    let directory = text_of(item.get("workdir"))
        .or_else(|| text_of(item.get("cwd")))
        .map_or_else(|| cwd.to_path_buf(), |p| cwd.join(codex_path(p)));
    match text_of(item.get("type")) {
        Some("FileChange") if item["status"] == "completed" => {
            for (path, change) in item.get("changes").and_then(Value::as_object).into_iter().flatten() {
                session.edit(&directory.join(codex_path(path)));
                if let Some(to) = text_of(change.get("move_path")) {
                    session.edit(&directory.join(codex_path(to)));
                }
            }
        }
        Some("CommandExecution") => {
            if let Some(command) = codex_command(item) {
                let output = text_of(item.get("aggregated_output")).unwrap_or("");
                let success = item["status"] == "completed" || item["exit_code"] == 0;
                shell_effects(&command, &directory, output, success, session);
            }
        }
        _ => {}
    }
}

/// Keep at most one JSONL record and the calls still awaiting their results.
/// Large transcripts contain many prompts, images and duplicate event types.
fn transcript(path: &str, client: Client, cwd: &Path, session: &mut Session) {
    let Ok(file) = fs::File::open(path) else { return };
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut pending = HashMap::new();
    let mut line = String::new();
    while let Ok(1..) = reader.read_line(&mut line) {
        let relevant = match client {
            Client::Claude => {
                line.contains("\"tool_use\"")
                    || line.contains("worktreePath")
                    || (!pending.is_empty() && line.contains("\"tool_result\""))
            }
            Client::Codex => {
                line.contains("\"item_completed\"")
                    && (line.contains("\"CommandExecution\"") || line.contains("\"FileChange\""))
            }
        };
        if relevant {
            if let Ok(entry) = serde_json::from_str::<Value>(&line) {
                match client {
                    Client::Claude => claude_entry(&entry, cwd, &mut pending, session),
                    Client::Codex => codex_entry(&entry, cwd, session),
                }
            }
        }
        line.clear();
    }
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

struct Dirty {
    path: String,
    original: Option<String>,
    index: String,
}

fn dirty(root: &Path) -> Option<Vec<Dirty>> {
    let status = git(root, &["status", "--porcelain=v2", "-z", "-uall"])?;
    let mut entries = status.split_terminator('\0');
    let mut files = Vec::new();
    while let Some(entry) = entries.next() {
        // Porcelain v2 records the mode and staged blob separately from
        // the working copy. Split only the fixed fields: paths may contain spaces.
        let (path, index, original) = match entry.as_bytes().first()? {
            b'?' => (entry.get(2..)?, String::new(), None),
            kind @ (b'1' | b'2') => {
                let renamed = *kind == b'2';
                let fields: Vec<_> = entry.splitn(if renamed { 10 } else { 9 }, ' ').collect();
                let index = format!("{}:{}:{}", fields.get(4)?, fields.get(5)?, fields.get(7)?);
                let original = if renamed { Some(entries.next()?.to_owned()) } else { None };
                (*fields.last()?, index, original)
            }
            b'u' => {
                let (stages, path) = entry.split_at(entry.match_indices(' ').nth(9)?.0);
                (&path[1..], stages.into(), None)
            }
            _ => continue,
        };
        // Git lists nested repositories with a trailing slash. Each is a
        // separate target if this session used or created it.
        if !path.ends_with('/') {
            files.push(Dirty { path: path.to_owned(), original, index });
        }
    }
    Some(files)
}

type Hashes = BTreeMap<String, String>;

/// Use Git's blob hashes, without running filters or writing any objects.
/// Never follow a symlink to read a file outside the checkout.
fn hashes(root: &Path, files: &[Dirty]) -> Option<Hashes> {
    let mut hashes = Hashes::new();
    let mut regular = Vec::new();
    for file in files {
        let path = file.path.as_str();
        let full = root.join(path);
        let value = match fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_file() => {
                regular.push(path);
                continue;
            }
            Ok(meta) if meta.is_symlink() => format!("link:{}", fs::read_link(full).ok()?.display()),
            Ok(_) => "directory".into(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => "deleted".into(),
            Err(_) => return None,
        };
        hashes.insert(path.into(), value);
    }
    // Bound argv size, not the number of paths inspected.
    for chunk in regular.chunks(128) {
        let mut args = vec!["hash-object", "--no-filters", "--"];
        args.extend_from_slice(chunk);
        let output = git(root, &args)?;
        let mut ids = output.lines();
        for path in chunk {
            hashes.insert((*path).into(), ids.next()?.to_owned());
        }
    }
    for file in files {
        let hash = hashes.get_mut(&file.path)?;
        hash.push(':');
        hash.push_str(&file.index);
    }
    Some(hashes)
}

fn state_file(event: &Value, client: Client) -> Option<PathBuf> {
    let id = text_of(event.get("session_id")).filter(|id| crate::valid_session(id))?;
    let client = match client {
        Client::Claude => "claude",
        Client::Codex => "codex",
    };
    Some(crate::state_directory()?.join("local-work").join(format!("{client}-{id}")).join("baseline.json"))
}

// The bool records a shell that could write here, even before its result
// reaches the transcript (a background formatter, for example).
type Baselines = BTreeMap<PathBuf, (bool, Hashes)>;

fn baselines(path: &Path) -> Option<Baselines> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(BTreeMap::new()),
        Err(_) => None,
    }
}

/// First contact is serialized per session. Parallel tool invocations must
/// never replace an earlier baseline with the result of the first edit.
pub fn snapshot(event: &Value, client: Client) -> Option<()> {
    let path = state_file(event, client)?;
    let cwd = codex_path(text_of(event.get("cwd"))?);
    let input = event.get("tool_input")?;
    let mut session = Session::default();
    session.target(&cwd);
    let dir = text_of(input.get("workdir"))
        .or_else(|| text_of(input.get("cwd")))
        .map_or(cwd.clone(), |p| cwd.join(codex_path(p)));
    match text_of(event.get("tool_name"))? {
        "Bash" => shell_effects(&codex_command(input)?, &dir, "", false, &mut session),
        "apply_patch" => {
            for line in text_of(input.get("command"))?.lines() {
                for header in ["*** Update File: ", "*** Add File: ", "*** Delete File: ", "*** Move to: "] {
                    if let Some(name) = line.strip_prefix(header) {
                        session.edit(&dir.join(name));
                    }
                }
            }
        }
        _ => edit_paths(input, &dir, &mut session),
    }
    if session.targets.is_empty() {
        return Some(());
    }
    let _lock = crate::lock(path.parent()?, crate::HOOK_LOCK_WAIT)?;
    let mut before = baselines(&path)?;
    let mut changed = false;
    for (root, target) in session.targets {
        if let Some((shell, _)) = before.get_mut(&root) {
            changed |= target.shell && !*shell;
            *shell |= target.shell;
        } else if let Some(files) = dirty(&root) {
            if let Some(values) = hashes(&root, &files) {
                before.insert(root, (target.shell, values));
                changed = true;
            }
        }
    }
    if changed {
        crate::write_json(&path, &json!(before)).ok()?;
    }
    Some(())
}

fn uncommitted(root: &Path, target: &Target, before: Option<&Hashes>) -> Option<usize> {
    let before = before.filter(|_| target.shell);
    if !target.created && target.written.is_empty() && before.is_none() {
        return Some(0);
    }
    let files = dirty(root)?;
    let mut count = 0;
    let mut compare = Vec::new();
    for file in files {
        if target.created
            || target.written.contains(&root.join(&file.path))
            || file.original.as_ref().is_some_and(|old| target.written.contains(&root.join(old)))
        {
            count += 1;
        } else if let Some(before) = before {
            if before.contains_key(&file.path) {
                compare.push(file);
            } else {
                count += 1;
            }
        }
    }
    if let (Some(before), Some(current)) = (before, hashes(root, &compare)) {
        count += current.iter().filter(|(name, hash)| before.get(*name) != Some(*hash)).count();
    }
    Some(count)
}

// The supervisor gives the entire Stop handler four seconds. Share one
// deadline across repositories and batches, including local ancestry checks.
const PR_TIMEOUT: &str = "timed out verifying remote PR heads";
type PrSources = Result<HashMap<String, String>, &'static str>;

struct PullRequests {
    deadline: Instant,
    // Linked worktrees share one listing, including a failed lookup.
    by_repo: Mutex<HashMap<String, Arc<OnceLock<PrSources>>>>,
}

impl PullRequests {
    fn sources(root: &Path) -> PrSources {
        let remotes = git(root, &["remote"]).ok_or("could not list remotes")?;
        let remote = remotes
            .lines()
            .find(|&name| name == "origin")
            .or_else(|| remotes.lines().next())
            .ok_or("no remote configured")?;
        let output = git_command(root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["ls-remote", "--", remote, "refs/pull/*/head"])
            .output()
            .map_err(|_| "could not run git ls-remote")?;
        if !output.status.success() {
            return Err("could not reach the remote to verify PR heads");
        }

        // ls-remote patterns can match a ref suffix. Accept only PR heads.
        let listing = String::from_utf8_lossy(&output.stdout);
        let ids: Vec<_> = listing
            .lines()
            .filter_map(|line| {
                let (id, name) = line.split_once('\t')?;
                let number = name.strip_prefix("refs/pull/")?.strip_suffix("/head")?;
                (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some(id)
            })
            .collect();
        // Walk locally present heads together. %S identifies a source head
        // for each candidate, so even hundreds of unrelated PRs cost at
        // most one merge-base check per session commit. Bound argv size.
        let mut sources = HashMap::new();
        for chunk in ids.chunks(512) {
            let mut args = vec!["log", "--ignore-missing", "--no-notes", "--no-show-signature", "--format=%H %S"];
            args.extend_from_slice(chunk);
            args.extend(["--not", "--remotes", "--"]);
            let local = git(root, &args).ok_or("could not check local PR objects")?;
            for line in local.lines() {
                let (commit, head) = line.split_once(' ').ok_or("could not read local PR history")?;
                sources.insert(commit.to_owned(), head.to_owned());
            }
        }
        Ok(sources)
    }

    // Return a block before the supervisor's deadline, even if the remote
    // stalls. The supervisor owns cleanup of the hook's descendants.
    fn lookup(&self, root: &Path) -> PrSources {
        let remaining = self.deadline.checked_duration_since(Instant::now()).ok_or(PR_TIMEOUT)?;
        let (send, receive) = mpsc::channel();
        let root = root.to_owned();
        std::thread::Builder::new()
            .spawn(move || {
                let _ = send.send(Self::sources(&root));
            })
            .map_err(|_| "could not start the remote check")?;
        receive.recv_timeout(remaining).map_err(|_| PR_TIMEOUT)?
    }

    fn remove_published(&self, root: &Path, local: &mut HashSet<String>) -> Result<(), &'static str> {
        if local.is_empty() {
            return Ok(());
        }
        let repo = git(root, &["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .ok_or("could not identify the repository")?;
        let listing = self.by_repo.lock().unwrap().entry(repo).or_default().clone();
        let sources = listing.get_or_init(|| self.lookup(root)).as_ref().map_err(|&err| err)?;
        let mut result = Ok(());
        local.retain(|id| {
            let Some(head) = sources.get(id) else { return true };
            if Instant::now() >= self.deadline {
                result = Err(PR_TIMEOUT);
                return true;
            }
            git(root, &["merge-base", "--is-ancestor", id, head]).is_none()
        });
        result
    }
}

/// Only a worktree we created owns its whole HEAD. A branch we created
/// remains a target after switching away. Explicit commit IDs are checked
/// independently, including when no local branch points to them anymore.
fn unpushed(root: &Path, target: &Target) -> (HashSet<String>, Option<String>) {
    let mut local = HashSet::new();
    let mut branch = None;
    for name in target.branches.iter().map(String::as_str).chain(target.created.then_some("HEAD")) {
        let revision = if name == "HEAD" { "HEAD".into() } else { format!("refs/heads/{name}") };
        if let Some(ids) = git(root, &["rev-list", &revision, "--not", "--remotes", "--"]) {
            if !ids.is_empty() && name != "HEAD" {
                branch = Some(name.to_owned());
            }
            local.extend(ids.lines().map(str::to_owned));
        }
    }
    for (sha, name) in &target.commits {
        let Some(id) = git(root, &["rev-parse", "--verify", "--quiet", &format!("{sha}^{{commit}}")]) else {
            continue;
        };
        if !local.contains(&id)
            && git(root, &["for-each-ref", "--count=1", "--contains", &id, "refs/remotes"])
                .is_some_and(|refs| refs.is_empty())
        {
            local.insert(id);
            branch = Some(name.clone());
        }
    }
    (local, branch)
}

fn check(root: &Path, target: &Target, before: Option<&Hashes>, prs: &PullRequests) -> Option<Finding> {
    let uncommitted = uncommitted(root, target, before).unwrap_or_default();
    let (mut local, branch) = unpushed(root, target);
    let verification_error = prs.remove_published(root, &mut local).err();
    let unpushed = local.len() as u64;
    if unpushed == 0 && uncommitted == 0 {
        return None;
    }
    let branch = branch
        .or_else(|| git(root, &["branch", "--show-current"]))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "detached HEAD".into());
    let name = root.file_name()?.to_string_lossy().into_owned();
    Some(Finding { name, branch, created: target.created, unpushed, verification_error, uncommitted })
}

fn describe(finding: &Finding, limit: usize) -> String {
    let mut parts = Vec::new();
    if finding.unpushed > 0 {
        let plural = if finding.unpushed == 1 { "" } else { "s" };
        parts.push(format!("{} unpushed commit{plural}", finding.unpushed));
    }
    if let Some(error) = finding.verification_error {
        parts.push(error.into());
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
    for limit in [60, 30, 12, 4] {
        for shown in (1..=findings.len().min(8)).rev() {
            let mut items: Vec<String> = findings[..shown].iter().map(|f| describe(f, limit)).collect();
            if shown < findings.len() {
                items.push(format!("and {} more", findings.len() - shown));
            }
            let items = items.join("; ");
            let reason = if findings[0].verification_error.is_some() {
                format!(
                    "GitHub publication unverified: {items}. Retry the remote check. Push any local work \
                     to a branch (never directly to main). Stopping stays blocked until verified."
                )
            } else {
                format!(
                    "Your work is not on GitHub yet: {items}. Commit it and push to a remote branch (never \
                     directly to main; a WIP commit is fine when you stop to wait). Stopping stays blocked \
                     until it is pushed; if a push fails, fix the cause."
                )
            };
            let line = json!({"decision": "block", "reason": reason}).to_string();
            if crate::forwarded_len(&line) <= crate::MAX_OUTPUT {
                return Some(line);
            }
        }
    }
    None
}

pub fn line(event: &Value, client: Client) -> Option<String> {
    let prs = PullRequests {
        deadline: Instant::now() + Duration::from_secs(3),
        by_repo: Mutex::default(),
    };
    let cwd = codex_path(text_of(event.get("cwd"))?);
    let mut session = Session::default();
    session.target(&cwd);
    if let Some(path) = text_of(event.get("transcript_path")) {
        transcript(path, client, &cwd, &mut session);
    }
    let before = state_file(event, client).and_then(|path| baselines(&path)).unwrap_or_default();
    for (root, (shell, _)) in &before {
        if *shell && root.join(".git").exists() {
            session.targets.entry(root.clone()).or_default().shell = true;
        }
    }
    let mut findings = Vec::new();
    let targets: Vec<_> = session.targets.into_iter().collect();
    // Limit concurrent Git processes, never the number of repositories.
    for batch in targets.chunks(8) {
        std::thread::scope(|scope| {
            let checks: Vec<_> = batch
                .iter()
                .map(|(root, target)| scope.spawn(|| check(root, target, before.get(root).map(|(_, hashes)| hashes), &prs)))
                .collect();
            findings.extend(checks.into_iter().filter_map(|check| check.join().ok().flatten()));
        });
    }
    // Keep a remote error visible even if the supervisor's message limit
    // forces us to elide other findings.
    findings.sort_by_key(|f| f.verification_error.is_none());
    block(&findings)
}
