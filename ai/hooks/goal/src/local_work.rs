//! A Stop owns its cwd and structured Agent worktree results. The transcript
//! file's birth time bounds both dirty paths and the current branch's commits.
//! A prompt, a shell script or another checkout's reflog cannot assign work.

use crate::{clip, forwarded_len, policy, MAX_OUTPUT};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq)]
pub enum Client {
    Claude,
    Codex,
}

/// Codex writes `cwd` as a file URL; percent-escapes are decoded.
fn cwd_path(text: &str) -> PathBuf {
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

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(args)
        .output()
        .ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim_end_matches('\n').to_owned())
}

/// Only GitHub repository paths can be sent to the commit-to-PR API. Never
/// forward a remote URL (which may contain credentials) or its error text.
fn github_repo(root: &Path) -> Option<String> {
    let remotes = git(root, &["remote"])?;
    let name = remotes
        .lines()
        .find(|&name| name == "origin")
        .or_else(|| remotes.lines().next())?;
    let url = git(root, &["remote", "get-url", "--", name])?;
    let path = ["git@github.com:", "https://github.com/", "ssh://git@github.com/"]
        .iter()
        .find_map(|prefix| url.strip_prefix(prefix))?
        .trim_end_matches('/');
    let repo = path.strip_suffix(".git").unwrap_or(path);
    let valid = |part: &str| {
        !matches!(part, "" | "." | "..") && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    };
    if !repo.split_once('/').is_some_and(|(owner, name)| valid(owner) && valid(name)) {
        return None;
    }
    Some(repo.to_owned())
}

/// The commit-to-PR endpoint also returns open and abandoned PRs. A merged
/// PR covers exactly its head and the history reachable from that head.
pub fn merged_heads(pulls: &[Value]) -> impl Iterator<Item = &str> {
    pulls.iter()
        .filter(|pr| pr["merged_at"].as_str().is_some_and(|date| !date.is_empty()))
        .filter_map(|pr| pr["head"]["sha"].as_str())
        .filter(|head| head.len() == 40 && head.bytes().all(|b| b.is_ascii_hexdigit()))
}

type Lookup<'a> = dyn Fn(&str, &str) -> Option<Vec<Value>> + 'a;

pub fn github(repo: &str, commit: &str) -> Option<Vec<Value>> {
    let output = Command::new("gh")
        .env("GH_PROMPT_DISABLED", "1")
        .args(["api", "--hostname", "github.com", &format!("repos/{repo}/commits/{commit}/pulls")])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn merged(root: &Path, commit: &str, lookup: &Lookup) -> bool {
    let Some(pulls) = github_repo(root).and_then(|repo| lookup(&repo, commit)) else { return false };
    let matches = merged_heads(&pulls).any(|head| {
        head == commit || git(root, &["merge-base", "--is-ancestor", commit, head]).is_some()
    });
    matches
}

fn block(root: &Path, detail: &str) -> String {
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    for limit in [180, 80, 32, 12, 4] {
        let reason = format!(
            "{} ({}). If authorized, commit and push to a named branch (never the default). \
             Respect holds. If blocked, preserve the work and report why.",
            clip(&name, limit), clip(detail, limit)
        );
        let line = json!({"decision":"block","reason":reason}).to_string();
        if forwarded_len(&line) <= MAX_OUTPUT {
            return line;
        }
    }
    unreachable!("two four-character strings fit even as escaped surrogate pairs")
}

fn inspect(root: &Path, start: SystemTime, progress: &Sender<Option<String>>, lookup: &Lookup) -> Option<String> {
    let status = git(
        root,
        &["status", "--porcelain=v2", "--branch", "--no-ahead-behind", "-z", "-uall", "--no-renames"],
    )?;
    let mut branch = None;
    let mut head = None;
    for record in status.split_terminator('\0') {
        if let Some(oid) = record.strip_prefix("# branch.oid ") {
            head = Some(oid);
        } else if let Some(name) = record.strip_prefix("# branch.head ") {
            branch = Some(name);
        } else {
            // Only split the fixed fields. Paths can contain whitespace.
            let path = match record.as_bytes().first() {
                Some(b'1') => record.splitn(9, ' ').nth(8),
                Some(b'u') => record.splitn(11, ' ').nth(10),
                Some(b'?') => record.get(2..),
                _ => continue,
            };
            let Some(path) = path else { continue };
            if root.join(path).symlink_metadata().and_then(|m| m.modified()).is_ok_and(|t| t > start) {
                return Some(block(root, &format!("dirty {path}")));
            }
        }
    }
    let head = head.filter(|oid| *oid != "(initial)")?;
    let branch = branch?;
    // Git records commit times in whole seconds. Filter instead of stopping
    // at an old commit because committer timestamps can run backwards.
    let since = format!("--since-as-filter=@{}", start.duration_since(UNIX_EPOCH).ok()?.as_secs());
    let mut covered = Vec::new();
    loop {
        let mut args = vec!["rev-list", "-1", &since, head, "--not", "--remotes"];
        args.extend(covered.iter().map(String::as_str));
        args.push("--");
        let commit = git(root, &args).filter(|sha| !sha.is_empty())?;
        let line = block(root, &format!("unpublished {branch}@{}", &commit[..12]));
        // Publish the finding before any more I/O. Only a confirmed merge
        // can withdraw it, even if the supervisor's deadline is close.
        progress.send(Some(line.clone())).ok()?;
        if !merged(root, &commit, lookup) {
            return Some(line);
        }
        progress.send(None).ok()?;
        if commit == head {
            return None;
        }
        // A backdated tip can have multiple recent, unrelated parents.
        covered.push(commit);
    }
}

pub fn line(
    event: &Value,
    client: Client,
    progress: &Sender<Option<String>>,
    mut turn: Option<&mut policy::Turn>,
    lookup: &Lookup,
) -> Option<String> {
    let file = fs::File::open(event["transcript_path"].as_str()?).ok()?;
    let start = file.metadata().ok()?.created().ok()?;
    let cwd = event["cwd"].as_str().map(cwd_path);
    let root = cwd.and_then(|cwd| git(&cwd, &["rev-parse", "--show-toplevel"])).map(PathBuf::from);
    if let Some(line) = root.as_deref().and_then(|root| inspect(root, start, progress, lookup)) {
        return Some(line);
    }
    // Codex exposes no structured Agent worktree result. No rollout scan
    // is needed to obtain the creation time.
    if client == Client::Codex {
        return None;
    }
    let mut seen: HashSet<_> = root.into_iter().collect();
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if turn.is_none() && !line.contains("\"worktreePath\"") {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(turn) = turn.as_mut() {
            turn.observe(&entry);
        }
        if entry["type"] != "user" || entry["isSidechain"] == true {
            continue;
        }
        let Some(path) = entry["toolUseResult"]["worktreePath"].as_str() else { continue };
        let tree = Path::new(path);
        // A removed worktree must never resolve to its enclosing repository.
        if tree.is_absolute() && seen.insert(tree.to_owned()) && tree.join(".git").is_file() {
            if let Some(line) = inspect(tree, start, progress, lookup) {
                return Some(line);
            }
        }
    }
}
