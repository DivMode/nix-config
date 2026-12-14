use crate::flow::*;
use crate::ledger::{Ledger, LedgerEntry};
use crate::repo::{canonical_key_of_remote, Protocol, RepoRef};
use crate::system::{classify, redact};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ROOT: &str = "/dev-root";
const KEY: &str = "github.com/acme/widget";
const SSH: &str = "git@github.com:acme/widget.git";

#[derive(Clone)]
enum Node {
    Git {
        origin: Option<String>,
        linked: bool,
    },
    Plain {
        empty: bool,
    },
    Symlink,
}

#[derive(Default)]
struct State {
    nodes: BTreeMap<PathBuf, Node>,
    registered: BTreeSet<PathBuf>,
    /// project_visible answers false this many times after registering.
    invisible_reads: u32,
    remote: Option<RemoteFailureKind>,
    clone_fails: Option<RemoteFailureKind>,
    t3_down: bool,
    threads: Vec<(PathBuf, String, String, String)>, // root, title, createdAt, id
    start_fails_after_creating: bool,
    start_refused: bool,
    calls: Vec<String>,
}

#[derive(Clone, Default)]
struct Fake {
    s: Arc<Mutex<State>>,
    clock: Arc<AtomicU32>,
}

impl Fake {
    fn with(f: impl FnOnce(&mut State)) -> Fake {
        let fake = Fake::default();
        f(&mut fake.s.lock().unwrap());
        fake
    }
    fn calls(&self, prefix: &str) -> usize {
        self.s
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|c| c.starts_with(prefix))
            .count()
    }
    fn log(&self, c: String) {
        self.s.lock().unwrap().calls.push(c);
    }
}

fn p(name: &str) -> PathBuf {
    Path::new(ROOT).join(name)
}

impl Host for Fake {
    fn environment_id(&self) -> Result<String, String> {
        Ok("env-local".into())
    }
    fn child_dirs(&self, root: &Path) -> Result<Vec<PathBuf>, String> {
        let s = self.s.lock().unwrap();
        Ok(s.nodes
            .iter()
            .filter(|(k, n)| k.parent() == Some(root) && !matches!(n, Node::Symlink))
            .map(|(k, _)| k.clone())
            .collect())
    }
    fn path_state(&self, path: &Path) -> PathState {
        match self.s.lock().unwrap().nodes.get(path) {
            None => PathState::Missing,
            Some(Node::Symlink) => PathState::Symlink,
            Some(Node::Plain { empty: true }) => PathState::EmptyDir,
            Some(_) => PathState::NonEmptyDir,
        }
    }
    fn git_checkout(&self, dir: &Path) -> Option<GitCheckout> {
        match self.s.lock().unwrap().nodes.get(dir) {
            Some(Node::Git { origin, linked }) => Some(GitCheckout {
                origin: origin.clone(),
                linked_worktree: *linked,
            }),
            _ => None,
        }
    }
    fn is_dirty(&self, _dir: &Path) -> Option<bool> {
        Some(false)
    }
    fn local_default_branch(&self, _dir: &Path) -> Option<String> {
        Some("main".into())
    }
    fn remote_default_branch(&self, url: &str) -> Result<String, RemoteFailure> {
        self.log(format!("ls-remote {url}"));
        match self.s.lock().unwrap().remote {
            Some(kind) => Err(RemoteFailure {
                kind,
                detail: "remote said no".into(),
            }),
            None => Ok("main".into()),
        }
    }
    fn clone_into(&self, url: &str, dest: &Path) -> Result<(), RemoteFailure> {
        self.log(format!("clone {url} {}", dest.display()));
        // Slow enough that a concurrent caller would see the gap.
        std::thread::sleep(Duration::from_millis(50));
        let mut s = self.s.lock().unwrap();
        if let Some(kind) = s.clone_fails {
            return Err(RemoteFailure {
                kind,
                detail: "clone said no".into(),
            });
        }
        s.nodes.insert(
            dest.to_path_buf(),
            Node::Git {
                origin: Some(url.into()),
                linked: false,
            },
        );
        Ok(())
    }
    fn fetch(&self, _dir: &Path, branch: &str) -> Result<(), RemoteFailure> {
        self.log(format!("fetch {branch}"));
        Ok(())
    }
    fn add_project(&self, root: &Path, _title: &str) -> Result<AddOutcome, String> {
        self.log(format!("add {}", root.display()));
        let mut s = self.s.lock().unwrap();
        if s.t3_down {
            return Err("no server".into());
        }
        if s.registered.insert(root.to_path_buf()) {
            Ok(AddOutcome::Created(Some("proj-1".into())))
        } else {
            Ok(AddOutcome::AlreadyExists)
        }
    }
    fn project_visible(&self, root: &Path) -> Result<Option<Option<String>>, String> {
        self.log("visible".into());
        let mut s = self.s.lock().unwrap();
        if s.invisible_reads > 0 {
            s.invisible_reads -= 1;
            return Ok(None);
        }
        Ok(s.registered.contains(root).then_some(None))
    }
    fn find_threads(&self, root: &Path, title: &str, since: &str) -> Result<Vec<String>, String> {
        self.log("find".into());
        let s = self.s.lock().unwrap();
        Ok(s.threads
            .iter()
            .filter(|(r, t, c, _)| r == root && t == title && c.as_str() >= since)
            .map(|(_, _, _, id)| id.clone())
            .collect())
    }
    fn start_thread(&self, root: &Path, spec: &LaunchSpec) -> Result<String, String> {
        self.log(format!("start {} {}", spec.base_ref, spec.title));
        let now = self.now_rfc3339();
        let mut s = self.s.lock().unwrap();
        if s.start_refused {
            s.start_refused = false;
            return Err("refused before creating a thread".into());
        }
        let id = format!("thread-{}", s.threads.len() + 1);
        s.threads
            .push((root.to_path_buf(), spec.title.clone(), now, id.clone()));
        if s.start_fails_after_creating {
            s.start_fails_after_creating = false;
            return Err("reply lost".into());
        }
        Ok(id)
    }
    fn now_rfc3339(&self) -> String {
        format!(
            "2026-01-01T00:00:{:02}.000Z",
            self.clock.fetch_add(1, Ordering::SeqCst)
        )
    }
    fn sleep(&self, _d: Duration) {}
}

struct Env {
    ledger: Ledger,
    cfg: Config,
    _dir: TempDir,
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn env() -> Env {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "t3-ensure-project-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    Env {
        ledger: Ledger::new(dir.clone(), Duration::from_secs(5)),
        cfg: Config {
            developer_root: PathBuf::from(ROOT),
            protocol: Protocol::Ssh,
            confirm_attempts: 5,
            confirm_delay: Duration::ZERO,
        },
        _dir: TempDir(dir),
    }
}

fn req(objective: Option<&str>) -> Request {
    Request {
        repository: "https://github.com/acme/widget".into(),
        objective: objective.map(str::to_string),
        request_id: objective.map(|_| "task-1".to_string()),
        ..Request::default()
    }
}

// --- Normalization: every accepted spelling maps to T3's canonical key, and
// anything that is not exactly one GitHub repository is refused.

#[test]
fn remote_spellings_share_one_canonical_key() {
    for s in [
        "acme/widget",
        "Acme/Widget",
        "github.com/acme/widget",
        "https://github.com/Acme/widget",
        "https://github.com/acme/widget.git",
        "https://github.com/acme/widget/",
        "https://user:secret@github.com/acme/widget.git",
        "git@github.com:acme/widget.git",
        "git@github.com:acme/widget",
        "ssh://git@github.com/acme/widget.git",
        "ssh://git@github.com:22/acme/widget",
        "  acme/widget  ",
    ] {
        assert_eq!(
            RepoRef::parse(s).map(|r| r.canonical_key()),
            Ok(KEY.to_string()),
            "{s}"
        );
    }
    let r = RepoRef::parse("https://tok@github.com/acme/widget").unwrap();
    assert_eq!(r.clone_url(Protocol::Ssh), SSH);
    assert!(!format!("{r:?}").contains("tok"));
}

#[test]
fn non_repositories_are_refused() {
    for s in [
        "",
        "widget",
        "gitlab.com/acme/widget",
        "https://github.com/acme/widget/tree/main",
        "https://github.com:8443/acme/widget",
        "acme/..",
        "-acme/widget",
        "acme/wid get",
        "file:///tmp/acme/widget",
    ] {
        assert!(RepoRef::parse(s).is_err(), "{s}");
    }
    assert_eq!(
        canonical_key_of_remote("git@gitlab.com:acme/widget.git"),
        None
    );
}

#[test]
fn git_errors_are_classified_and_secrets_redacted() {
    assert_eq!(
        classify("ERROR: Repository not found.\nfatal: Could not read from remote repository."),
        RemoteFailureKind::NotFound
    );
    assert_eq!(
        classify("git@github.com: Permission denied (publickey)."),
        RemoteFailureKind::Auth
    );
    assert_eq!(
        classify("ssh: Could not resolve host: github.com"),
        RemoteFailureKind::Network
    );
    let r = redact(
        "fatal: unable to access 'https://x-access-token:ghp_SECRET@github.com/acme/widget.git/'",
    );
    assert!(
        !r.contains("ghp_SECRET") && r.contains("https://<redacted>@github.com"),
        "{r}"
    );
}

// --- Existing checkouts are found by origin and reused, never cloned again.

#[test]
fn registered_checkout_is_reused_without_network() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("widget"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
        s.registered.insert(p("widget"));
    });
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::Ready, "{}", o.detail);
    assert_eq!(o.project.unwrap()["registration"], "existing");
    assert_eq!(fake.calls("ls-remote") + fake.calls("clone"), 0);
}

#[test]
fn checkout_under_another_folder_name_is_found_by_origin() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("other"),
            Node::Git {
                origin: Some("https://github.com/acme/other".into()),
                linked: false,
            },
        );
        s.nodes.insert(
            p("widget-src"),
            Node::Git {
                origin: Some("https://github.com/ACME/widget.git".into()),
                linked: false,
            },
        );
        s.nodes.insert(
            p("widget-wt"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: true,
            },
        );
    });
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::Ready, "{}", o.detail);
    assert_eq!(
        o.checkout.unwrap()["path"],
        p("widget-src").display().to_string()
    );
    assert_eq!(o.project.unwrap()["registration"], "created");
    assert_eq!(fake.calls("clone"), 0);
}

#[test]
fn two_checkouts_without_the_conventional_name_are_ambiguous() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("a"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
        s.nodes.insert(
            p("b"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
    });
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::AmbiguousCheckout);
    assert!(o.status.needs_user());
    assert_eq!(fake.calls("add"), 0);
}

// --- The conventional folder is never overwritten or adopted when it holds
// something else.

#[test]
fn wrong_origin_non_git_and_symlink_destinations_change_nothing() {
    let cases: Vec<Node> = vec![
        Node::Git {
            origin: Some("git@github.com:someone/widget.git".into()),
            linked: false,
        },
        Node::Git {
            origin: None,
            linked: false,
        },
        Node::Plain { empty: false },
        Node::Symlink,
    ];
    for node in cases {
        let e = env();
        let fake = Fake::with(|s| {
            s.nodes.insert(p("widget"), node.clone());
        });
        let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("do it")));
        assert_eq!(o.status, Status::CheckoutConflict, "{}", o.detail);
        assert_eq!(
            fake.calls("clone") + fake.calls("add") + fake.calls("start"),
            0
        );
    }
}

// --- Missing repositories are cloned once; a refused clone leaves nothing
// registered.

#[test]
fn missing_repository_is_cloned_and_registered() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(p("widget"), Node::Plain { empty: true });
    });
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::Ready, "{}", o.detail);
    assert_eq!(o.checkout.unwrap()["action"], "cloned");
    assert_eq!(
        fake.calls(&format!("clone {SSH} {}", p("widget").display())),
        1
    );
    // The second call reuses everything.
    let again = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(again.status, Status::Ready);
    assert_eq!(again.project.unwrap()["registration"], "existing");
    assert_eq!(fake.calls("clone"), 1);
}

#[test]
fn access_and_network_failures_write_nothing() {
    for (kind, status) in [
        (RemoteFailureKind::Auth, Status::AccessDenied),
        (RemoteFailureKind::NotFound, Status::RepositoryNotFound),
        (RemoteFailureKind::Network, Status::NetworkUnavailable),
    ] {
        let e = env();
        let fake = Fake::with(|s| s.remote = Some(kind));
        let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("x")));
        assert_eq!(o.status, status);
        assert_eq!(
            fake.calls("clone") + fake.calls("add") + fake.calls("start"),
            0
        );
    }
    let e = env();
    let fake = Fake::with(|s| s.clone_fails = Some(RemoteFailureKind::Other));
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::CloneFailed);
    assert_eq!(fake.calls("add"), 0);
}

// --- Registration is confirmed by a bounded read-only retry.

#[test]
fn registration_is_confirmed_after_a_lagging_read() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("widget"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
        s.invisible_reads = 2;
    });
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::Ready, "{}", o.detail);
    assert_eq!(fake.calls("visible"), 3);
    assert_eq!(fake.calls("add"), 1, "never registers twice to confirm");
}

#[test]
fn registration_never_visible_is_reported_not_launched() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("widget"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
        s.invisible_reads = 99;
    });
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("x")));
    assert_eq!(o.status, Status::RegistrationUnconfirmed);
    assert_eq!(fake.calls("visible"), 5);
    assert_eq!(fake.calls("start"), 0);
}

// --- A launch happens at most once per request id.

#[test]
fn repeated_launch_reuses_the_thread_without_any_work() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("widget"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
    });
    let first = ensure(
        &fake,
        &e.ledger,
        &e.cfg,
        &req(Some("Fix the build\nmore detail")),
    );
    assert_eq!(first.status, Status::Launched, "{}", first.detail);
    let launch = first.launch.unwrap();
    assert_eq!(launch["baseRef"], "origin/main");
    assert_eq!(launch["title"], "Fix the build");
    let before = fake.s.lock().unwrap().calls.len();
    let second = ensure(
        &fake,
        &e.ledger,
        &e.cfg,
        &req(Some("Fix the build\nmore detail")),
    );
    assert_eq!(second.status, Status::AlreadyLaunched);
    assert_eq!(second.launch.unwrap()["threadId"], launch["threadId"]);
    assert_eq!(
        fake.s.lock().unwrap().calls.len(),
        before,
        "no git or T3 call on a repeat"
    );
    assert_eq!(fake.calls("start"), 1);
}

#[test]
fn same_request_id_for_another_objective_is_a_conflict() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("widget"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
    });
    let mut a = req(Some("one"));
    a.request_id = Some("job-1".into());
    assert_eq!(
        ensure(&fake, &e.ledger, &e.cfg, &a).status,
        Status::Launched
    );
    let mut b = req(Some("two"));
    b.request_id = Some("job-1".into());
    assert_eq!(
        ensure(&fake, &e.ledger, &e.cfg, &b).status,
        Status::RequestConflict
    );
    let mut c = req(Some("one"));
    c.request_id = Some("job-2".into());
    assert_eq!(
        ensure(&fake, &e.ledger, &e.cfg, &c).status,
        Status::Launched,
        "a new id launches again on purpose"
    );
    assert_eq!(fake.calls("start"), 2);
}

#[test]
fn a_lost_launch_reply_is_adopted_not_repeated() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("widget"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
        s.start_fails_after_creating = true;
    });
    let first = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(first.status, Status::LaunchFailed);
    let retry = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(retry.status, Status::AlreadyLaunched, "{}", retry.detail);
    assert_eq!(retry.launch.unwrap()["threadId"], "thread-1");
    assert_eq!(fake.calls("start"), 1);
}

#[test]
fn a_claim_that_never_launched_is_launched_once_on_retry() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("widget"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
    });
    // A run that claimed the launch and stopped before starting a thread.
    e.ledger
        .write(&LedgerEntry {
            request_id: "task-1".into(),
            canonical_key: KEY.into(),
            objective_digest: fnv1a(b"objective"),
            workspace_root: p("widget").display().to_string(),
            title: "objective".into(),
            base_ref: "origin/main".into(),
            claimed_at: "2025-12-31T23:59:00.000Z".into(),
            thread_id: None,
        })
        .unwrap();
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(o.status, Status::Launched, "{}", o.detail);
    assert_eq!(fake.calls("find"), 1);
    assert_eq!(fake.calls("start"), 1);
}

#[test]
fn concurrent_onboarding_clones_and_launches_once() {
    let e = Arc::new(env());
    let fake = Fake::default();
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let (e, fake) = (Arc::clone(&e), fake.clone());
            std::thread::spawn(move || {
                ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective"))).status
            })
        })
        .collect();
    let mut statuses: Vec<Status> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    statuses.sort_by_key(|s| s.as_str());
    assert_eq!(
        statuses,
        vec![
            Status::AlreadyLaunched,
            Status::AlreadyLaunched,
            Status::AlreadyLaunched,
            Status::Launched
        ]
    );
    assert_eq!(fake.calls("clone"), 1);
    assert_eq!(fake.s.lock().unwrap().registered.len(), 1);
    assert_eq!(fake.calls("start"), 1);
}

#[test]
fn another_environment_is_refused_before_any_work() {
    let e = env();
    let fake = Fake::default();
    let mut r = req(Some("x"));
    r.environment_id = Some("env-elsewhere".into());
    let o = ensure(&fake, &e.ledger, &e.cfg, &r);
    assert_eq!(o.status, Status::WrongEnvironment);
    assert!(fake.s.lock().unwrap().calls.is_empty());
}

#[test]
fn t3_down_keeps_the_clone_and_reports() {
    let e = env();
    let fake = Fake::with(|s| s.t3_down = true);
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::T3Unavailable);
    assert_eq!(o.checkout.unwrap()["action"], "cloned");
    assert!(!o.status.needs_user());
}

// --- Review round: a hidden staging clone is never the checkout, a launch
// needs the caller's request id, and recovery never takes another request's
// thread.

#[test]
fn a_leftover_staging_clone_is_not_adopted() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p(".t3-ensure-project-widget-4242"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
    });
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::Ready, "{}", o.detail);
    let checkout = o.checkout.unwrap();
    assert_eq!(checkout["path"], p("widget").display().to_string());
    assert_eq!(checkout["action"], "cloned");
}

#[test]
fn an_objective_without_a_request_id_does_nothing() {
    let e = env();
    let fake = Fake::default();
    let mut r = req(Some("update dependencies"));
    r.request_id = None;
    let o = ensure(&fake, &e.ledger, &e.cfg, &r);
    assert_eq!(o.status, Status::InvalidRequest);
    assert!(fake.s.lock().unwrap().calls.is_empty());
}

#[test]
fn recovery_never_adopts_another_requests_thread() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p("widget"),
            Node::Git {
                origin: Some(SSH.into()),
                linked: false,
            },
        );
        s.start_refused = true;
    });
    let mut one = req(Some("same objective"));
    one.request_id = Some("job-1".into());
    assert_eq!(
        ensure(&fake, &e.ledger, &e.cfg, &one).status,
        Status::LaunchFailed
    );
    let mut two = req(Some("same objective"));
    two.request_id = Some("job-2".into());
    let launched = ensure(&fake, &e.ledger, &e.cfg, &two);
    assert_eq!(launched.status, Status::Launched);
    // job-1's retry sees job-2's thread (same title, later) but must not take it.
    let retry = ensure(&fake, &e.ledger, &e.cfg, &one);
    assert_eq!(retry.status, Status::Launched, "{}", retry.detail);
    assert_ne!(
        retry.launch.unwrap()["threadId"],
        launched.launch.unwrap()["threadId"]
    );
    assert_eq!(fake.calls("start"), 3);
}

#[test]
fn a_repository_hidden_by_its_own_name_is_reused() {
    let e = env();
    let fake = Fake::default();
    let mut r = req(None);
    r.repository = "acme/.github".into();
    let first = ensure(&fake, &e.ledger, &e.cfg, &r);
    assert_eq!(first.status, Status::Ready, "{}", first.detail);
    // A later caller spells it the way GitHub displays it.
    r.repository = "https://github.com/Acme/.GitHub".into();
    let again = ensure(&fake, &e.ledger, &e.cfg, &r);
    assert_eq!(again.status, Status::Ready, "{}", again.detail);
    assert_eq!(again.checkout.unwrap()["action"], "reused");
    assert_eq!(fake.calls("clone"), 1);
}
