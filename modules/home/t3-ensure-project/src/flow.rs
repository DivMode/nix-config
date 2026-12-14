//! The ensure state machine: resolve the checkout, clone only when missing,
//! register through T3, confirm, and launch at most once per request id.
//! Every side effect goes through `Host`, so the decisions are tested
//! without git, the network or a T3 server.

use crate::ledger::{Claim, LaunchState, Ledger, LedgerEntry};
use crate::repo::{canonical_key_of_remote, Protocol, RepoRef};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathState {
    Missing,
    Symlink,
    File,
    EmptyDir,
    NonEmptyDir,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCheckout {
    /// `remote.origin.url`, None when the repository has no origin.
    pub origin: Option<String>,
    /// A linked worktree (`.git` is a file), not a repository's main checkout.
    pub linked_worktree: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteFailureKind {
    Auth,
    NotFound,
    Network,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFailure {
    pub kind: RemoteFailureKind,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddOutcome {
    Created(Option<String>),
    Unarchived(Option<String>),
    AlreadyExists,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub title: String,
    pub message: String,
    pub base_ref: String,
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// Why `t3 thread start` gave no thread id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartFailure {
    /// Refused before any thread could exist: retrying is safe.
    NotSubmitted(String),
    /// The request may have reached T3 (a timeout, a lost reply, an error
    /// after the server began creating the thread). Never submitted again.
    Ambiguous(String),
}

pub trait Host {
    fn environment_id(&self) -> Result<String, String>;
    /// Direct child directories of `root` (symlinks excluded).
    fn child_dirs(&self, root: &Path) -> Result<Vec<PathBuf>, String>;
    /// Err when the path exists but cannot be inspected (permissions, I/O):
    /// only a path that is provably absent is `Missing`.
    fn path_state(&self, path: &Path) -> Result<PathState, String>;
    /// None when `dir` is not the top of a git checkout.
    fn git_checkout(&self, dir: &Path) -> Option<GitCheckout>;
    /// Uncommitted changes in the checkout (reported, never touched).
    fn is_dirty(&self, dir: &Path) -> Option<bool>;
    /// The default branch of the checkout's origin as recorded locally
    /// (`refs/remotes/origin/HEAD`); no network.
    fn local_default_branch(&self, dir: &Path) -> Option<String>;
    /// Reaches the remote with the user's existing git credentials and
    /// returns its default branch. Proves access before anything is written.
    fn remote_default_branch(&self, url: &str) -> Result<String, RemoteFailure>;
    /// Clones into `dest`, which is missing or an empty directory. Leaves
    /// nothing behind at `dest` on failure.
    fn clone_into(&self, url: &str, dest: &Path) -> Result<(), RemoteFailure>;
    fn fetch(&self, dir: &Path, branch: &str) -> Result<(), RemoteFailure>;
    /// `t3 project add`: T3 matches the exact workspace root.
    fn add_project(&self, root: &Path, title: &str) -> Result<AddOutcome, String>;
    /// Read-only: does the running server resolve `root` to a project? Some
    /// carries the project id when T3 reports one (it does once the project
    /// has a thread).
    fn project_visible(&self, root: &Path) -> Result<Option<Option<String>>, String>;
    /// Threads in the project whose title is exactly `title`.
    fn find_threads(&self, root: &Path, title: &str) -> Result<Vec<String>, String>;
    fn start_thread(&self, root: &Path, spec: &LaunchSpec) -> Result<String, StartFailure>;
    fn now_rfc3339(&self) -> String;
    fn sleep(&self, duration: Duration);
}

pub struct Config {
    pub developer_root: PathBuf,
    pub protocol: Protocol,
    pub confirm_attempts: u32,
    pub confirm_delay: Duration,
}

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub repository: String,
    pub environment_id: Option<String>,
    pub objective: Option<String>,
    pub request_id: Option<String>,
    pub title: Option<String>,
    pub base_ref: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// Every result the tool can return. `needs_user` marks the ones only a
/// person can resolve (access, a conflicting folder, a mistaken request);
/// the rest are retried or reported, never handed to the user as a chore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ready,
    Launched,
    AlreadyLaunched,
    InvalidRequest,
    WrongEnvironment,
    RequestConflict,
    AccessDenied,
    RepositoryNotFound,
    NetworkUnavailable,
    CheckoutConflict,
    AmbiguousCheckout,
    CloneFailed,
    T3Unavailable,
    RegistrationUnconfirmed,
    LaunchFailed,
    LaunchUnresolved,
    Busy,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ready => "ready",
            Status::Launched => "launched",
            Status::AlreadyLaunched => "already_launched",
            Status::InvalidRequest => "invalid_request",
            Status::WrongEnvironment => "wrong_environment",
            Status::RequestConflict => "request_conflict",
            Status::AccessDenied => "access_denied",
            Status::RepositoryNotFound => "repository_not_found",
            Status::NetworkUnavailable => "network_unavailable",
            Status::CheckoutConflict => "checkout_conflict",
            Status::AmbiguousCheckout => "ambiguous_checkout",
            Status::CloneFailed => "clone_failed",
            Status::T3Unavailable => "t3_unavailable",
            Status::RegistrationUnconfirmed => "registration_unconfirmed",
            Status::LaunchFailed => "launch_failed",
            Status::LaunchUnresolved => "launch_unresolved",
            Status::Busy => "busy",
        }
    }
    pub fn ok(self) -> bool {
        matches!(
            self,
            Status::Ready | Status::Launched | Status::AlreadyLaunched
        )
    }
    pub fn needs_user(self) -> bool {
        matches!(
            self,
            Status::WrongEnvironment
                | Status::RequestConflict
                | Status::AccessDenied
                | Status::RepositoryNotFound
                | Status::CheckoutConflict
                | Status::AmbiguousCheckout
                | Status::LaunchUnresolved
        )
    }
    /// 0 success, 3 needs a person, 1 anything else (2 is usage, from main).
    pub fn exit_code(self) -> i32 {
        if self.ok() {
            0
        } else if self.needs_user() {
            3
        } else {
            1
        }
    }
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub status: Status,
    pub detail: String,
    pub remediation: Option<String>,
    pub repository: Option<RepoRef>,
    pub environment_id: Option<String>,
    pub checkout: Option<Value>,
    pub project: Option<Value>,
    pub launch: Option<Value>,
    pub warnings: Vec<String>,
}

impl Outcome {
    fn new(status: Status, detail: impl Into<String>) -> Outcome {
        Outcome {
            status,
            detail: detail.into(),
            remediation: None,
            repository: None,
            environment_id: None,
            checkout: None,
            project: None,
            launch: None,
            warnings: Vec::new(),
        }
    }
    fn fix(mut self, remediation: impl Into<String>) -> Outcome {
        self.remediation = Some(remediation.into());
        self
    }

    pub fn to_json(&self, protocol: Protocol) -> Value {
        json!({
            "status": self.status.as_str(),
            "ok": self.status.ok(),
            "needsUser": self.status.needs_user(),
            "detail": self.detail,
            "remediation": self.remediation,
            "repository": self.repository.as_ref().map(|r| json!({
                "canonicalKey": r.canonical_key(),
                "owner": r.owner,
                "name": r.name,
                "cloneUrl": r.clone_url(protocol),
            })),
            "environmentId": self.environment_id,
            "checkout": self.checkout,
            "project": self.project,
            "launch": self.launch,
            "warnings": self.warnings,
        })
    }
}

struct Ctx {
    repo: RepoRef,
    key: String,
    environment_id: String,
    warnings: Vec<String>,
}

impl Ctx {
    fn out(&self, status: Status, detail: impl Into<String>) -> Outcome {
        let mut o = Outcome::new(status, detail);
        o.repository = Some(self.repo.clone());
        o.environment_id = Some(self.environment_id.clone());
        o.warnings = self.warnings.clone();
        o
    }
}

/// A request id names one launch: the caller's own task id. It is required
/// with an objective. A derived id would never expire, so a routine objective
/// ("update dependencies") could never run again.
pub fn request_id_for(given: Option<&str>) -> Result<String, String> {
    match given {
        Some(id) => {
            let id = id.trim();
            let ok = (1..=128).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'));
            if ok {
                Ok(id.to_string())
            } else {
                Err("--request-id must be 1 to 128 characters of A-Z, a-z, 0-9, '.', '_', '-' or ':'".into())
            }
        }
        None => Err(
            "--request-id is required with --objective: name the launch with the caller's task id"
                .into(),
        ),
    }
}

pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The marker every launch title ends in. It is derived from the request id
/// alone, so it is the same on every attempt, and no other request's thread
/// (or a thread started by hand) carries it. It is how a launch whose reply
/// was lost is found again: `t3 thread list` shows titles.
pub fn launch_marker(request_id: &str) -> String {
    format!("t3e-{:016x}", fnv1a(request_id.as_bytes()))
}

/// Digest of every parameter the caller chose, so a reused request id that
/// changes any of them is refused instead of silently launching the old one.
pub fn request_digest(key: &str, objective: &str, req: &Request) -> u64 {
    let v = json!([
        key,
        objective,
        req.title.as_deref().map(str::trim),
        req.base_ref.as_deref().map(str::trim),
        req.provider,
        req.model,
    ]);
    fnv1a(v.to_string().as_bytes())
}

fn default_title(objective: &str) -> String {
    let line = objective
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let t: String = line.chars().take(80).collect();
    if t.is_empty() {
        "Task".into()
    } else {
        t
    }
}

pub fn ensure(host: &dyn Host, ledger: &Ledger, cfg: &Config, req: &Request) -> Outcome {
    let repo = match RepoRef::parse(&req.repository) {
        Ok(r) => r,
        Err(e) => {
            return Outcome::new(Status::InvalidRequest, e)
                .fix("Pass a GitHub repository as owner/name or its HTTPS or SSH URL.")
        }
    };
    let key = repo.canonical_key();
    let environment_id = match host.environment_id() {
        Ok(id) => id,
        Err(e) => {
            let mut o = Outcome::new(Status::T3Unavailable, e);
            o.repository = Some(repo);
            return o.fix("Start T3 Code (or its background service) on this machine and retry.");
        }
    };
    let mut ctx = Ctx {
        repo,
        key,
        environment_id,
        warnings: Vec::new(),
    };

    if let Some(wanted) = req.environment_id.as_deref() {
        if wanted != ctx.environment_id {
            return ctx
                .out(
                    Status::WrongEnvironment,
                    format!("this machine is T3 environment {}, not {wanted}", ctx.environment_id),
                )
                .fix("Run this command on the machine that hosts that environment, or use the MCP recipe with that environmentId.");
        }
    }

    // The launch identity is settled before any work, so a repeated call for
    // a launch already made returns without touching git, the network or T3.
    let objective = req
        .objective
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    // T3 0.1.16's launch handler stores `title: firstLineTitle(e.title) ??
    // e.title` (server bundle in app.asar), so a later line would drop the
    // marker that finds a launch again.
    if req
        .title
        .as_deref()
        .is_some_and(|t| t.contains(['\r', '\n', '\u{2028}', '\u{2029}']))
    {
        return ctx.out(Status::InvalidRequest, "--title must be a single line");
    }
    let launch_key = match objective {
        None => None,
        Some(obj) => match request_id_for(req.request_id.as_deref()) {
            Ok(id) => Some((id, request_digest(&ctx.key, obj, req))),
            Err(e) => return ctx.out(Status::InvalidRequest, e),
        },
    };
    // Only a finished launch is answered without the lock: a record in any
    // other state may belong to a caller that is submitting right now.
    if let Some((id, digest)) = &launch_key {
        match ledger.read(id) {
            Ok(Some(entry)) => {
                if entry.canonical_key != ctx.key || entry.request_digest != *digest {
                    return request_conflict(&ctx, id);
                }
                if let (LaunchState::Launched, Some(thread)) =
                    (entry.state, entry.thread_id.as_deref())
                {
                    return already_launched(&ctx, &entry, thread, "reused");
                }
            }
            Ok(None) => {}
            Err(e) => {
                return ctx.out(
                    Status::LaunchFailed,
                    format!("launch ledger unreadable: {e}"),
                )
            }
        }
    }

    let _lock = match ledger.lock_repository(&ctx.key) {
        Ok(l) => l,
        Err(e) => {
            return ctx
                .out(Status::Busy, e)
                .fix("Another onboarding of this repository is still running; retry once it ends.")
        }
    };

    // 1. Find the checkout, cloning only when none exists.
    let (root, action) = match resolve_checkout(host, cfg, &mut ctx) {
        Ok(found) => found,
        Err(o) => return *o,
    };
    let checkout = match host.git_checkout(&root) {
        Some(c) => c,
        None => {
            return ctx.out(
                Status::CloneFailed,
                format!("{} is not a git checkout after cloning", root.display()),
            )
        }
    };
    // Re-read the origin right before registering: the folder T3 registers
    // must be this repository, whatever happened since the scan.
    if checkout
        .origin
        .as_deref()
        .and_then(canonical_key_of_remote)
        .as_deref()
        != Some(ctx.key.as_str())
    {
        return wrong_origin(&ctx, &root, checkout.origin.as_deref());
    }
    let checkout_json = json!({
        "path": root.display().to_string(),
        "action": action,
        "dirty": host.is_dirty(&root),
        "originKey": ctx.key,
    });

    // 2. Register, then confirm through a read-only lookup.
    let registration = match host.add_project(&root, &ctx.repo.name) {
        Ok(r) => r,
        Err(e) => {
            let mut o = ctx.out(Status::T3Unavailable, format!("t3 project add failed: {e}"));
            o.checkout = Some(checkout_json);
            return o.fix("Check that T3 Code's server runs on this machine (`t3 status`), then retry; the clone is kept and reused.");
        }
    };
    let (registration_name, mut project_id) = match &registration {
        AddOutcome::Created(id) => ("created", id.clone()),
        AddOutcome::Unarchived(id) => ("unarchived", id.clone()),
        AddOutcome::AlreadyExists => ("existing", None),
    };
    let mut visible = false;
    let mut last_error = None;
    for attempt in 0..cfg.confirm_attempts.max(1) {
        if attempt > 0 {
            host.sleep(cfg.confirm_delay);
        }
        match host.project_visible(&root) {
            Ok(Some(seen)) => {
                visible = true;
                project_id = project_id.or(seen);
                break;
            }
            Ok(None) => last_error = None,
            Err(e) => last_error = Some(e),
        }
    }
    let project_json = json!({
        "workspaceRoot": root.display().to_string(),
        "registration": registration_name,
        "projectId": project_id,
    });
    if !visible {
        let mut o = ctx.out(
            Status::RegistrationUnconfirmed,
            match last_error {
                Some(e) => format!("T3 did not resolve {} to a project: {e}", root.display()),
                None => format!(
                    "T3 did not resolve {} to a project after {} reads",
                    root.display(),
                    cfg.confirm_attempts
                ),
            },
        );
        o.checkout = Some(checkout_json);
        o.project = Some(project_json);
        return o.fix("Retry the same command; registration is idempotent. If it persists, check `t3 status`.");
    }

    let Some((request_id, digest)) = launch_key else {
        let mut o = ctx.out(
            Status::Ready,
            "the repository is checked out and registered in T3",
        );
        o.checkout = Some(checkout_json);
        o.project = Some(project_json);
        return o;
    };
    let objective = objective.unwrap_or_default();

    // 3. Launch once. The lock is held, so no other caller is submitting:
    // a record found here is from a run that has ended.
    let title = format!(
        "{} [{}]",
        req.title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| default_title(objective)),
        launch_marker(&request_id)
    );
    let fresh = LedgerEntry {
        request_id: request_id.clone(),
        canonical_key: ctx.key.clone(),
        request_digest: digest,
        workspace_root: root.display().to_string(),
        title,
        base_ref: None,
        state: LaunchState::Claimed,
        submitted_at: None,
        thread_id: None,
    };
    let claimed = match ledger.claim(&fresh) {
        Ok(c) => c,
        Err(e) => return ctx.out(Status::LaunchFailed, format!("launch ledger: {e}")),
    };
    if let Claim::Existing(entry) = claimed {
        if entry.canonical_key != ctx.key || entry.request_digest != digest {
            return request_conflict(&ctx, &request_id);
        }
        match (entry.state, entry.thread_id.clone()) {
            (LaunchState::Launched, Some(thread)) => {
                return already_launched(&ctx, &entry, &thread, "reused")
            }
            // A run submitted this launch and never learned the outcome.
            (LaunchState::Submitting, _) | (LaunchState::Launched, None) => {
                let mut o = reconcile(host, ledger, cfg, &mut ctx, entry, false);
                o.checkout = Some(checkout_json);
                o.project = Some(project_json);
                return o;
            }
            // Claimed but never submitted: nothing can exist in T3 yet.
            (LaunchState::Claimed, _) => {}
        }
    }

    let base_ref = match req
        .base_ref
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(b) => b.to_string(),
        None => match host.local_default_branch(&root) {
            Some(branch) => format!("origin/{branch}"),
            None => match host.remote_default_branch(&ctx.repo.clone_url(cfg.protocol)) {
                Ok(branch) => format!("origin/{branch}"),
                Err(f) => {
                    let mut o = remote_failure(&ctx, f);
                    o.checkout = Some(checkout_json);
                    o.project = Some(project_json);
                    return o;
                }
            },
        },
    };
    if let Some(branch) = base_ref.strip_prefix("origin/") {
        if let Err(f) = host.fetch(&root, branch) {
            ctx.warnings.push(format!(
                "could not fetch {base_ref} ({}); the worktree starts from the last fetched commit",
                f.detail
            ));
        }
    }
    // Recorded durably before the call: from here on, a crash or a lost
    // reply leaves `Submitting`, which is reconciled and never resubmitted.
    let submitting = LedgerEntry {
        base_ref: Some(base_ref.clone()),
        state: LaunchState::Submitting,
        submitted_at: Some(host.now_rfc3339()),
        ..fresh
    };
    if let Err(e) = ledger.write(&submitting) {
        return ctx
            .out(Status::LaunchFailed, format!("launch ledger: {e}"))
            .fix("Nothing was launched. Retry with the same request id once the state folder is writable.");
    }
    let spec = LaunchSpec {
        title: submitting.title.clone(),
        message: objective.to_string(),
        base_ref,
        provider: req.provider.clone(),
        model: req.model.clone(),
    };
    let mut o = match host.start_thread(&root, &spec) {
        Ok(thread) => record_launch(
            ledger,
            &mut ctx,
            submitting,
            thread,
            Status::Launched,
            "launched",
        ),
        Err(StartFailure::NotSubmitted(e)) => {
            // T3 refused before creating anything: the request may be
            // submitted again.
            let reopened = LedgerEntry {
                state: LaunchState::Claimed,
                submitted_at: None,
                ..submitting
            };
            let mut o = ctx.out(
                Status::LaunchFailed,
                format!("T3 refused the launch before creating a thread: {e}"),
            );
            if let Err(w) = ledger.write(&reopened) {
                o.warnings.push(format!("could not reopen the request ({w}); a retry reports it unresolved instead of launching"));
            }
            o.fix("Nothing was launched. Fix the cause above, then retry with the same request id.")
        }
        Err(StartFailure::Ambiguous(e)) => {
            ctx.warnings
                .push(format!("t3 thread start gave no thread id: {e}"));
            reconcile(host, ledger, cfg, &mut ctx, submitting, true)
        }
    };
    o.checkout = Some(checkout_json);
    o.project = Some(project_json);
    o
}

/// Finds the thread a submitted launch created, by the marker in its title,
/// with a bounded number of read-only lookups. Exactly one match is adopted.
/// None is not proof that nothing was created (T3 may still be creating it,
/// or a reply was lost on its way out), so it is reported, never relaunched.
fn reconcile(
    host: &dyn Host,
    ledger: &Ledger,
    cfg: &Config,
    ctx: &mut Ctx,
    entry: LedgerEntry,
    submitted_now: bool,
) -> Outcome {
    let root = PathBuf::from(&entry.workspace_root);
    let mut last_error = None;
    for attempt in 0..cfg.confirm_attempts.max(1) {
        if attempt > 0 {
            host.sleep(cfg.confirm_delay);
        }
        match host.find_threads(&root, &entry.title) {
            Ok(found) if found.len() == 1 => {
                let thread = found[0].clone();
                return if submitted_now {
                    record_launch(ledger, ctx, entry, thread, Status::Launched, "launched")
                } else {
                    record_launch(
                        ledger,
                        ctx,
                        entry,
                        thread,
                        Status::AlreadyLaunched,
                        "adopted",
                    )
                };
            }
            Ok(found) if found.len() > 1 => {
                let mut o = ctx.out(
                    Status::LaunchUnresolved,
                    format!(
                        "{} threads carry this request's title: {}",
                        found.len(),
                        found.join(", ")
                    ),
                );
                o.launch = Some(launch_json(&entry, None, "unresolved"));
                return o.fix("Nothing was launched again. Keep the thread you want in T3 and archive the others; this request id stays unresolved.");
            }
            Ok(_) => last_error = None,
            Err(e) => last_error = Some(e),
        }
    }
    let seen = match last_error {
        Some(e) => format!("T3 could not be read: {e}"),
        None => format!(
            "no thread titled '{}' after {} reads",
            entry.title,
            cfg.confirm_attempts.max(1)
        ),
    };
    let mut o = ctx.out(
        Status::LaunchUnresolved,
        format!(
            "a launch was submitted{} and its outcome is unknown: {seen}",
            entry
                .submitted_at
                .as_deref()
                .map(|t| format!(" at {t}"))
                .unwrap_or_default()
        ),
    );
    o.launch = Some(launch_json(&entry, None, "unresolved"));
    o.fix(format!(
        "Nothing was launched again. Rerun the same command later: it adopts the thread once T3 lists one titled '{}'. Only if T3 has no such thread, launch with a new request id.",
        entry.title
    ))
}

fn record_launch(
    ledger: &Ledger,
    ctx: &mut Ctx,
    entry: LedgerEntry,
    thread: String,
    status: Status,
    action: &str,
) -> Outcome {
    let done = LedgerEntry {
        state: LaunchState::Launched,
        thread_id: Some(thread.clone()),
        ..entry
    };
    if let Err(e) = ledger.write(&done) {
        // The record stays `Submitting`; the next call finds the thread by
        // its marker instead of launching again.
        ctx.warnings.push(format!(
            "launched, but could not record it in the ledger: {e}"
        ));
    }
    let mut o = ctx.out(
        status,
        if status == Status::Launched {
            "launched a thread in the project"
        } else {
            "this request already launched a thread; nothing was repeated"
        },
    );
    o.launch = Some(launch_json(&done, Some(&thread), action));
    o
}

fn launch_json(entry: &LedgerEntry, thread: Option<&str>, action: &str) -> Value {
    json!({
        "requestId": entry.request_id,
        "threadId": thread,
        "title": entry.title,
        "baseRef": entry.base_ref,
        "workspaceRoot": entry.workspace_root,
        "action": action,
    })
}

fn already_launched(ctx: &Ctx, entry: &LedgerEntry, thread: &str, action: &str) -> Outcome {
    let mut o = ctx.out(
        Status::AlreadyLaunched,
        "this request already launched a thread; nothing was repeated",
    );
    o.launch = Some(launch_json(entry, Some(thread), action));
    o
}

fn request_conflict(ctx: &Ctx, id: &str) -> Outcome {
    ctx.out(
        Status::RequestConflict,
        format!("request id {id} already names a launch for another repository or objective"),
    )
    .fix("Use a new --request-id for a different launch.")
}

fn wrong_origin(ctx: &Ctx, root: &Path, origin: Option<&str>) -> Outcome {
    let found = match origin {
        None => "no origin remote".to_string(),
        Some(url) => match canonical_key_of_remote(url) {
            Some(k) => format!("origin {k}"),
            None => "an origin that is not a GitHub repository".to_string(),
        },
    };
    ctx.out(
        Status::CheckoutConflict,
        format!("{} is a git checkout with {found}, not {}", root.display(), ctx.key),
    )
    .fix("Nothing was changed. Move or rename that folder, or pass the repository it actually holds.")
}

fn remote_failure(ctx: &Ctx, f: RemoteFailure) -> Outcome {
    match f.kind {
        RemoteFailureKind::Auth => ctx
            .out(Status::AccessDenied, f.detail)
            .fix("This machine's git credentials cannot read the repository. Grant access on GitHub or sign in; this tool never changes credentials."),
        RemoteFailureKind::NotFound => ctx
            .out(Status::RepositoryNotFound, f.detail)
            .fix("Check the owner/name. GitHub also answers 'not found' for a private repository these credentials cannot see."),
        RemoteFailureKind::Network => ctx
            .out(Status::NetworkUnavailable, f.detail)
            .fix("GitHub was not reachable. Retry when the network is back; nothing was written."),
        RemoteFailureKind::Other => ctx.out(Status::CloneFailed, f.detail),
    }
}

/// Finds the one main checkout of the repository directly under the
/// developer root, or clones it to `<root>/<name>`.
fn resolve_checkout(
    host: &dyn Host,
    cfg: &Config,
    ctx: &mut Ctx,
) -> Result<(PathBuf, &'static str), Box<Outcome>> {
    let dirs = host.child_dirs(&cfg.developer_root).map_err(|e| {
        Box::new(
            ctx.out(
                Status::CheckoutConflict,
                format!("cannot read {}: {e}", cfg.developer_root.display()),
            )
            .fix("The developer folder must be mounted and readable; nothing was written."),
        )
    })?;
    let conventional = cfg.developer_root.join(&ctx.repo.name);
    // Hidden folders are skipped: an interrupted clone's staging folder, or a
    // scratch copy, has the right origin but is not the checkout. The
    // destination itself always counts, since a repository such as `.github`
    // is hidden by its own name. Its name is compared ignoring case: GitHub
    // and the developer volume both do.
    let matches: Vec<PathBuf> = dirs
        .into_iter()
        .filter(|d| {
            d.file_name().is_some_and(|n| {
                let n = n.to_string_lossy();
                !n.starts_with('.') || n.eq_ignore_ascii_case(&ctx.repo.name)
            })
        })
        .filter(|d| {
            host.git_checkout(d).is_some_and(|c| {
                !c.linked_worktree
                    && c.origin
                        .as_deref()
                        .and_then(canonical_key_of_remote)
                        .as_deref()
                        == Some(ctx.key.as_str())
            })
        })
        .collect();
    match matches.len() {
        1 => return Ok((matches[0].clone(), "reused")),
        n if n > 1 => {
            if matches.contains(&conventional) {
                ctx.warnings.push(format!(
                    "{n} checkouts have this origin; using {}",
                    conventional.display()
                ));
                return Ok((conventional, "reused"));
            }
            let list: Vec<String> = matches.iter().map(|p| p.display().to_string()).collect();
            return Err(Box::new(
                ctx.out(Status::AmbiguousCheckout, format!("several checkouts have origin {}: {}", ctx.key, list.join(", ")))
                    .fix("Keep one checkout of the repository (or name one after the repository) and retry."),
            ));
        }
        _ => {}
    }
    let state = host.path_state(&conventional).map_err(|e| {
        Box::new(
            ctx.out(
                Status::CheckoutConflict,
                format!("cannot inspect {}: {e}", conventional.display()),
            )
            .fix(
                "Nothing was changed. Make that folder readable (or check the volume), then retry.",
            ),
        )
    })?;
    match state {
        PathState::Missing | PathState::EmptyDir => {}
        PathState::Symlink => {
            return Err(Box::new(
                ctx.out(Status::CheckoutConflict, format!("{} is a symlink", conventional.display()))
                    .fix("Nothing was changed. Replace the symlink with the real checkout folder, or remove it, and retry."),
            ))
        }
        PathState::File => {
            return Err(Box::new(
                ctx.out(Status::CheckoutConflict, format!("{} is a file", conventional.display()))
                    .fix("Nothing was changed. Move that file and retry."),
            ))
        }
        PathState::NonEmptyDir => {
            return Err(Box::new(match host.git_checkout(&conventional) {
                Some(c) if c.linked_worktree => ctx
                    .out(Status::CheckoutConflict, format!("{} is a linked git worktree, not a main checkout", conventional.display()))
                    .fix("Nothing was changed. Move that worktree and retry."),
                Some(c) => wrong_origin(ctx, &conventional, c.origin.as_deref()),
                None => ctx
                    .out(Status::CheckoutConflict, format!("{} exists, is not empty and is not a git checkout", conventional.display()))
                    .fix("Nothing was changed or overwritten. Move that folder and retry."),
            }))
        }
    }
    let url = ctx.repo.clone_url(cfg.protocol);
    // Prove access first, so a denied or missing repository writes nothing.
    host.remote_default_branch(&url)
        .map_err(|f| Box::new(remote_failure(ctx, f)))?;
    host.clone_into(&url, &conventional)
        .map_err(|f| Box::new(remote_failure(ctx, f)))?;
    Ok((conventional, "cloned"))
}
