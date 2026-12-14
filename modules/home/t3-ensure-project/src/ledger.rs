//! Durable state outside T3: one JSON record per launch request, and one lock
//! file per repository. `t3 thread start` (T3 0.1.16) has no idempotency key,
//! so this ledger is what makes a launch happen at most once per request id.
//! Records hold the request id, repository key, title, base and a digest of
//! the request, never the objective itself or any credential.

use crate::flow::fnv1a;
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Where a launch request stands. Only `Claimed` may be submitted: a record
/// left in `Submitting` means a `t3 thread start` ran and its outcome is
/// unknown, so it is reconciled, never submitted again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchState {
    Claimed,
    Submitting,
    Launched,
}

impl LaunchState {
    fn as_str(self) -> &'static str {
        match self {
            LaunchState::Claimed => "claimed",
            LaunchState::Submitting => "submitting",
            LaunchState::Launched => "launched",
        }
    }
    fn parse(s: &str) -> Option<LaunchState> {
        match s {
            "claimed" => Some(LaunchState::Claimed),
            "submitting" => Some(LaunchState::Submitting),
            "launched" => Some(LaunchState::Launched),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerEntry {
    pub request_id: String,
    pub canonical_key: String,
    /// Digest of everything the caller asked for; a reused request id with
    /// any different parameter is a conflict.
    pub request_digest: u64,
    pub workspace_root: String,
    /// The launch title, ending in the request's marker.
    pub title: String,
    /// Resolved at submission.
    pub base_ref: Option<String>,
    pub state: LaunchState,
    pub submitted_at: Option<String>,
    pub thread_id: Option<String>,
}

pub enum Claim {
    New,
    Existing(LedgerEntry),
}

pub struct Ledger {
    dir: PathBuf,
    lock_wait: Duration,
}

/// Held for the whole onboarding of one repository; released on drop.
pub struct RepoLock {
    _file: File,
}

impl Ledger {
    pub fn new(dir: PathBuf, lock_wait: Duration) -> Ledger {
        Ledger { dir, lock_wait }
    }

    fn launches(&self) -> PathBuf {
        self.dir.join("launches")
    }

    fn entry_path(&self, request_id: &str) -> PathBuf {
        // Request ids are validated to a filename-safe alphabet; the digest
        // keeps the name short and free of ':'.
        self.launches()
            .join(format!("{:016x}.json", fnv1a(request_id.as_bytes())))
    }

    pub fn lock_repository(&self, canonical_key: &str) -> Result<RepoLock, String> {
        let dir = self.dir.join("locks");
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(format!("{}.lock", canonical_key.replace('/', "__")));
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(RepoLock { _file: file }),
                Err(TryLockError::WouldBlock) if started.elapsed() < self.lock_wait => {
                    sleep(Duration::from_millis(200))
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(format!(
                        "another onboarding of {canonical_key} held the lock for {}s",
                        self.lock_wait.as_secs()
                    ))
                }
                Err(TryLockError::Error(e)) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }

    pub fn read(&self, request_id: &str) -> Result<Option<LedgerEntry>, String> {
        let path = self.entry_path(request_id);
        match fs::read_to_string(&path) {
            Ok(text) => {
                let entry = decode(&text)
                    .ok_or_else(|| format!("{} is not a launch record", path.display()))?;
                if entry.request_id != request_id {
                    return Err(format!("{} belongs to another request id", path.display()));
                }
                Ok(Some(entry))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Creates the record only if none exists (O_EXCL), so two callers can
    /// never both believe they own the same launch.
    pub fn claim(&self, entry: &LedgerEntry) -> Result<Claim, String> {
        fs::create_dir_all(self.launches())
            .map_err(|e| format!("{}: {e}", self.launches().display()))?;
        let path = self.entry_path(&entry.request_id);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut f) => {
                f.write_all(encode(entry).as_bytes())
                    .and_then(|()| f.sync_all())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(Claim::New)
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => match self.read(&entry.request_id)? {
                Some(existing) => Ok(Claim::Existing(existing)),
                None => Err(format!("{} vanished while being read", path.display())),
            },
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Replaces a record atomically and durably: write a sibling, flush it,
    /// rename it over the record, then flush the folder, so a crash leaves
    /// either the old state or the new one.
    pub fn write(&self, entry: &LedgerEntry) -> Result<(), String> {
        let dir = self.launches();
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = self.entry_path(&entry.request_id);
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let result = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| {
                f.write_all(encode(entry).as_bytes())
                    .and_then(|()| f.sync_all())
            })
            .and_then(|()| fs::rename(&tmp, &path))
            .and_then(|()| File::open(&dir).and_then(|d| d.sync_all()));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result.map_err(|e| format!("{}: {e}", path.display()))
    }
}

fn encode(e: &LedgerEntry) -> String {
    let v = json!({
        "requestId": e.request_id,
        "canonicalKey": e.canonical_key,
        "requestDigest": format!("{:016x}", e.request_digest),
        "workspaceRoot": e.workspace_root,
        "title": e.title,
        "baseRef": e.base_ref,
        "state": e.state.as_str(),
        "submittedAt": e.submitted_at,
        "threadId": e.thread_id,
    });
    format!("{v:#}\n")
}

fn decode(text: &str) -> Option<LedgerEntry> {
    let v: Value = serde_json::from_str(text).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Some(LedgerEntry {
        request_id: s("requestId")?,
        canonical_key: s("canonicalKey")?,
        request_digest: u64::from_str_radix(&s("requestDigest")?, 16).ok()?,
        workspace_root: s("workspaceRoot")?,
        title: s("title")?,
        base_ref: s("baseRef"),
        state: LaunchState::parse(&s("state")?)?,
        submitted_at: s("submittedAt"),
        thread_id: s("threadId"),
    })
}
