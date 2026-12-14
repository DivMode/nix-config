//! Durable state outside T3: one JSON record per launch request, and one lock
//! file per repository. `t3 thread start` has no idempotency key, so this
//! ledger is what makes a launch happen at most once per request id.
//! Records hold the request id, repository key, title, base and a digest of
//! the objective, never the objective itself or any credential.

use crate::flow::fnv1a;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerEntry {
    pub request_id: String,
    pub canonical_key: String,
    pub objective_digest: u64,
    pub workspace_root: String,
    pub title: String,
    pub base_ref: String,
    pub claimed_at: String,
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

    /// Every thread id some request has recorded, so recovering one request
    /// never adopts another request's thread.
    pub fn recorded_threads(&self) -> Result<HashSet<String>, String> {
        let dir = self.launches();
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(HashSet::new()),
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        };
        let mut threads = HashSet::new();
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if let Some(thread) = decode(&text).and_then(|e| e.thread_id) {
                threads.insert(thread);
            }
        }
        Ok(threads)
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

    /// Replaces a record atomically (write a sibling, then rename).
    pub fn write(&self, entry: &LedgerEntry) -> Result<(), String> {
        fs::create_dir_all(self.launches())
            .map_err(|e| format!("{}: {e}", self.launches().display()))?;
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
            .and_then(|()| fs::rename(&tmp, &path));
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
        "objectiveDigest": format!("{:016x}", e.objective_digest),
        "workspaceRoot": e.workspace_root,
        "title": e.title,
        "baseRef": e.base_ref,
        "claimedAt": e.claimed_at,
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
        objective_digest: u64::from_str_radix(&s("objectiveDigest")?, 16).ok()?,
        workspace_root: s("workspaceRoot")?,
        title: s("title")?,
        base_ref: s("baseRef")?,
        claimed_at: s("claimedAt")?,
        thread_id: s("threadId"),
    })
}
