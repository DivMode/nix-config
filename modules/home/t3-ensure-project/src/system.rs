//! The real `Host`: git with the user's existing credentials and transport
//! (nothing here sets or reads one), and T3 Code's own `t3` CLI. Nothing
//! writes T3's database; registration and launch are `t3 project add` and
//! `t3 thread start`.

use crate::flow::{
    AddOutcome, GitCheckout, Host, LaunchSpec, PathState, RemoteFailure, RemoteFailureKind,
    StartFailure,
};
use serde_json::Value;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct System {
    pub t3: PathBuf,
    pub t3_home: PathBuf,
}

struct Output {
    success: bool,
    stdout: String,
    stderr: String,
}

const SPAWN_FAILED: &str = "could not start";
const GIT_QUERY: Duration = Duration::from_secs(120);
const GIT_CLONE: Duration = Duration::from_secs(1800);
const T3_CALL: Duration = Duration::from_secs(120);

/// Runs a command to completion or until `timeout`, then stops the child
/// this function started (and nothing else).
fn run(mut cmd: Command, stdin: Option<&str>, timeout: Duration) -> Result<Output, String> {
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{SPAWN_FAILED} {program}: {e}"))?;
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let text = text.to_string();
        spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        });
    }
    let mut out_pipe = child.stdout.take().ok_or("no stdout")?;
    let mut err_pipe = child.stderr.take().ok_or("no stderr")?;
    let out = spawn(move || {
        let mut s = String::new();
        let _ = out_pipe.read_to_string(&mut s);
        s
    });
    let err = spawn(move || {
        let mut s = String::new();
        let _ = err_pipe.read_to_string(&mut s);
        s
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => sleep(Duration::from_millis(100)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} timed out after {}s", timeout.as_secs()));
            }
            Err(e) => return Err(format!("{program}: {e}")),
        }
    };
    Ok(Output {
        success: status.success(),
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

/// Keeps the last meaningful lines of a tool's error output, with any
/// `scheme://user:secret@` credentials removed.
pub fn redact(text: &str) -> String {
    let mut lines: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut out = String::new();
            let mut rest = l;
            while let Some(i) = rest.find("://") {
                out.push_str(&rest[..i + 3]);
                rest = &rest[i + 3..];
                let end = rest
                    .find(|c: char| c == '/' || c.is_whitespace())
                    .unwrap_or(rest.len());
                if let Some(at) = rest[..end].rfind('@') {
                    out.push_str("<redacted>@");
                    rest = &rest[at + 1..];
                }
            }
            out.push_str(rest);
            out
        })
        .collect();
    if lines.len() > 4 {
        lines = lines.split_off(lines.len() - 4);
    }
    let joined = lines.join(" | ");
    joined.chars().take(400).collect()
}

pub fn classify(stderr: &str) -> RemoteFailureKind {
    let s = stderr.to_ascii_lowercase();
    let any = |needles: &[&str]| needles.iter().any(|n| s.contains(n));
    if any(&["repository not found", "does not exist", "404"]) {
        RemoteFailureKind::NotFound
    } else if any(&[
        "permission denied",
        "authentication failed",
        "could not read username",
        "terminal prompts disabled",
        "host key verification failed",
        "403",
    ]) {
        RemoteFailureKind::Auth
    } else if any(&[
        "could not resolve host",
        "timed out",
        "network is unreachable",
        "connection refused",
        "connection reset",
        "no route to host",
        "unable to access",
    ]) {
        RemoteFailureKind::Network
    } else {
        RemoteFailureKind::Other
    }
}

/// Which `t3 thread start` failures provably happened before T3 created a
/// thread. Everything else is ambiguous. Evidence, T3 Code 0.1.16:
/// - "No T3 Code project matches": the CLI resolves the project
///   (`cli.thread.resolveProject`) before it calls `t3_thread_launch`.
/// - "No thread was created": the server's own wording for refusals in the
///   launch handler that come before its create command (invalid worktree
///   base, unreadable current branch, title generation without a message).
/// - "The project was not found.": that handler's project lookup, also
///   before the create command.
/// - "No running T3 Code server uses": the CLI found no server state file,
///   before connecting to anything (`ThreadServerNotRunningError`).
/// - "This T3 Code server has no ": a tool the CLI needs does not exist, so
///   `t3_thread_launch` never ran (`ThreadToolMissingError`).
pub fn classify_start_failure(output: &str) -> StartFailure {
    let detail = redact(output);
    if [
        "No T3 Code project matches",
        "No thread was created",
        "The project was not found.",
        "No running T3 Code server uses",
        "This T3 Code server has no ",
    ]
    .iter()
    .any(|s| output.contains(s))
    {
        StartFailure::NotSubmitted(detail)
    } else {
        StartFailure::Ambiguous(detail)
    }
}

/// Makes a new, empty staging folder beside the destination. `create_dir`
/// fails on any existing path, so the folder returned is always one this
/// call created, and the only one a failed clone may remove.
pub fn create_staging(parent: &Path, name: &str) -> Result<PathBuf, RemoteFailure> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for attempt in 0..100u32 {
        let staging = parent.join(format!(
            ".t3-ensure-project-{name}-{}-{stamp:x}-{attempt}",
            std::process::id()
        ));
        match fs::create_dir(&staging) {
            Ok(()) => return Ok(staging),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(RemoteFailure {
                    kind: RemoteFailureKind::Other,
                    detail: format!(
                        "cannot create a staging folder in {}: {e}",
                        parent.display()
                    ),
                })
            }
        }
    }
    Err(RemoteFailure {
        kind: RemoteFailureKind::Other,
        detail: format!("no free staging folder name in {}", parent.display()),
    })
}

fn git() -> Command {
    let mut c = Command::new("git");
    // Never wait on a credential prompt nobody can answer.
    c.env("GIT_TERMINAL_PROMPT", "0");
    c
}

fn git_in(dir: &Path) -> Command {
    let mut c = git();
    c.arg("-C").arg(dir);
    c
}

fn remote(cmd: Command, timeout: Duration) -> Result<Output, RemoteFailure> {
    match run(cmd, None, timeout) {
        Ok(o) if o.success => Ok(o),
        Ok(o) => Err(RemoteFailure {
            kind: classify(&o.stderr),
            detail: redact(&o.stderr),
        }),
        Err(e) if e.contains("timed out") => Err(RemoteFailure {
            kind: RemoteFailureKind::Network,
            detail: e,
        }),
        Err(e) => Err(RemoteFailure {
            kind: RemoteFailureKind::Other,
            detail: e,
        }),
    }
}

impl System {
    fn t3(&self) -> Command {
        let mut c = Command::new(&self.t3);
        c.env("T3CODE_HOME", &self.t3_home);
        c
    }

    fn threads(&self, root: &Path) -> Result<Option<Vec<Value>>, String> {
        let mut c = self.t3();
        c.args(["thread", "list", "--json", "--project"]).arg(root);
        let o = run(c, None, T3_CALL)?;
        if o.success {
            return serde_json::from_str::<Value>(&o.stdout)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .map(Some)
                .ok_or_else(|| "t3 thread list printed no JSON list".to_string());
        }
        if o.stderr.contains("No T3 Code project matches")
            || o.stdout.contains("No T3 Code project matches")
        {
            return Ok(None);
        }
        Err(redact(&format!("{}\n{}", o.stdout, o.stderr)))
    }
}

impl Host for System {
    fn environment_id(&self) -> Result<String, String> {
        let path = self.t3_home.join("userdata/environment-id");
        let id = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let id = id.trim();
        if id.is_empty() {
            Err(format!("{} is empty", path.display()))
        } else {
            Ok(id.to_string())
        }
    }

    fn child_dirs(&self, root: &Path) -> Result<Vec<PathBuf>, String> {
        let mut dirs = Vec::new();
        for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                dirs.push(entry.path());
            }
        }
        dirs.sort();
        Ok(dirs)
    }

    fn path_state(&self, path: &Path) -> Result<PathState, String> {
        let fail = |e: std::io::Error| format!("{}: {e}", path.display());
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(PathState::Missing),
            Err(e) => Err(fail(e)),
            Ok(m) if m.file_type().is_symlink() => Ok(PathState::Symlink),
            Ok(m) if !m.is_dir() => Ok(PathState::File),
            Ok(_) => match fs::read_dir(path).map_err(fail)?.next() {
                None => Ok(PathState::EmptyDir),
                Some(Ok(_)) => Ok(PathState::NonEmptyDir),
                Some(Err(e)) => Err(fail(e)),
            },
        }
    }

    fn git_checkout(&self, dir: &Path) -> Option<GitCheckout> {
        let meta = fs::symlink_metadata(dir.join(".git")).ok()?;
        let linked_worktree = meta.is_file();
        if !linked_worktree && !meta.is_dir() {
            return None;
        }
        let mut c = git_in(dir);
        c.args(["config", "--get", "remote.origin.url"]);
        let origin = run(c, None, GIT_QUERY)
            .ok()
            .filter(|o| o.success)
            .map(|o| o.stdout.trim().to_string())
            .filter(|s| !s.is_empty());
        Some(GitCheckout {
            origin,
            linked_worktree,
        })
    }

    fn is_dirty(&self, dir: &Path) -> Option<bool> {
        let mut c = git_in(dir);
        c.args(["status", "--porcelain"]);
        run(c, None, GIT_QUERY)
            .ok()
            .filter(|o| o.success)
            .map(|o| !o.stdout.trim().is_empty())
    }

    fn local_default_branch(&self, dir: &Path) -> Option<String> {
        let mut c = git_in(dir);
        c.args([
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ]);
        let o = run(c, None, GIT_QUERY).ok().filter(|o| o.success)?;
        o.stdout
            .trim()
            .strip_prefix("origin/")
            .map(str::to_string)
            .filter(|b| !b.is_empty())
    }

    fn remote_default_branch(&self, url: &str) -> Result<String, RemoteFailure> {
        let mut c = git();
        c.args(["ls-remote", "--symref", url, "HEAD"]);
        let o = remote(c, GIT_QUERY)?;
        o.stdout
            .lines()
            .find_map(|l| {
                l.strip_prefix("ref: refs/heads/")
                    .and_then(|r| r.split('\t').next())
                    .map(str::to_string)
            })
            .ok_or_else(|| RemoteFailure {
                kind: RemoteFailureKind::Other,
                detail: "the remote has no default branch (an empty repository?)".into(),
            })
    }

    fn clone_into(&self, url: &str, dest: &Path) -> Result<(), RemoteFailure> {
        let parent = dest.parent().ok_or_else(|| RemoteFailure {
            kind: RemoteFailureKind::Other,
            detail: format!("{} has no parent folder", dest.display()),
        })?;
        let name = dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Clone beside the destination, then rename: the destination is
        // never a half-written checkout, and a folder that appeared there
        // meanwhile (non-empty) makes the rename fail instead of being merged.
        let staging = create_staging(parent, &name)?;
        let mut c = git();
        c.args(["clone", "--quiet", url]).arg(&staging);
        let cloned = remote(c, GIT_CLONE);
        let result = cloned.and_then(|_| {
            fs::rename(&staging, dest).map_err(|e| RemoteFailure {
                kind: RemoteFailureKind::Other,
                detail: format!("{} appeared while cloning: {e}", dest.display()),
            })
        });
        if result.is_err() {
            // `create_staging` made this folder itself (create_dir fails on
            // anything that already exists), so it is the only thing removed.
            let _ = fs::remove_dir_all(&staging);
        }
        result
    }

    fn fetch(&self, dir: &Path, branch: &str) -> Result<(), RemoteFailure> {
        let mut c = git_in(dir);
        c.args(["fetch", "--quiet", "origin", branch]);
        remote(c, GIT_QUERY).map(|_| ())
    }

    fn add_project(&self, root: &Path, title: &str) -> Result<AddOutcome, String> {
        let mut c = self.t3();
        c.args(["project", "add", "--title", title]).arg(root);
        let o = run(c, None, T3_CALL)?;
        let id_after = |prefix: &str| {
            o.stdout.lines().find_map(|l| {
                l.trim()
                    .strip_prefix(prefix)
                    .and_then(|r| r.split_whitespace().next())
                    .map(str::to_string)
            })
        };
        if o.success {
            if let Some(id) = id_after("Added project ") {
                return Ok(AddOutcome::Created(Some(id)));
            }
            if let Some(id) = id_after("Unarchived project ") {
                return Ok(AddOutcome::Unarchived(Some(id)));
            }
            return Ok(AddOutcome::Created(None));
        }
        let all = format!("{}\n{}", o.stdout, o.stderr);
        if all.contains("ProjectAlreadyExistsError")
            || all.contains("An active project already exists")
        {
            return Ok(AddOutcome::AlreadyExists);
        }
        Err(redact(&all))
    }

    fn project_visible(&self, root: &Path) -> Result<Option<Option<String>>, String> {
        Ok(self.threads(root)?.map(|threads| {
            threads.iter().find_map(|t| {
                t.get("projectId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
        }))
    }

    fn find_threads(&self, root: &Path, title: &str) -> Result<Vec<String>, String> {
        let threads = self.threads(root)?.unwrap_or_default();
        Ok(threads
            .iter()
            .filter(|t| t.get("title").and_then(Value::as_str) == Some(title))
            .filter_map(|t| {
                t.get("threadId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect())
    }

    fn start_thread(&self, root: &Path, spec: &LaunchSpec) -> Result<String, StartFailure> {
        let mut c = self.t3();
        c.args([
            "thread",
            "start",
            "--json",
            "--title",
            &spec.title,
            "--worktree",
            &spec.base_ref,
        ]);
        if let (Some(p), Some(m)) = (&spec.provider, &spec.model) {
            c.args(["--provider", p, "--model", m]);
        }
        // The objective goes on stdin, not argv, so `ps` never shows its body.
        // The title (by default its first line, at most 80 characters) is an
        // argument.
        c.arg(root).arg("-");
        let o = match run(c, Some(&spec.message), T3_CALL) {
            Ok(o) => o,
            // The command never started, so it sent nothing.
            Err(e) if e.starts_with(SPAWN_FAILED) => return Err(StartFailure::NotSubmitted(e)),
            Err(e) => return Err(StartFailure::Ambiguous(e)),
        };
        if !o.success {
            return Err(classify_start_failure(&format!(
                "{}\n{}",
                o.stdout, o.stderr
            )));
        }
        serde_json::from_str::<Value>(&o.stdout)
            .ok()
            .and_then(|v| {
                v.get("threadId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .ok_or_else(|| {
                StartFailure::Ambiguous("t3 thread start succeeded but printed no threadId".into())
            })
    }

    /// One second early, in T3's millisecond format, so it is a safe lower
    /// bound for a thread created in the same second.
    fn now_rfc3339(&self) -> String {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        utc(secs.saturating_sub(1))
    }

    fn sleep(&self, duration: Duration) {
        sleep(duration)
    }
}

pub fn utc(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}
