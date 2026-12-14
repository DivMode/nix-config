use crate::flow::*;
use crate::ledger::{LaunchState, Ledger, LedgerEntry};
use crate::repo::{canonical_key_of_remote, Protocol, RepoRef};
use crate::system::{classify, classify_start_failure, create_staging, redact, System};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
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
    Unreadable,
}

/// What one `t3 thread start` call does.
#[derive(Clone, Copy)]
enum Start {
    /// Creates the thread and answers with its id.
    Ok,
    /// T3 refuses before creating anything.
    Refused,
    /// The reply is lost; `created` says whether T3 made the thread, and
    /// `hidden_reads` how many listings miss it first.
    Lost { created: bool, hidden_reads: u32 },
}

struct Thread {
    root: PathBuf,
    title: String,
    id: String,
    hidden_reads: u32,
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
    threads: Vec<Thread>,
    /// Outcomes of successive start calls; Ok once it runs out.
    starts: VecDeque<Start>,
    calls: Vec<String>,
}

#[derive(Clone, Default)]
struct Fake {
    s: Arc<Mutex<State>>,
}

impl Fake {
    fn with(f: impl FnOnce(&mut State)) -> Fake {
        let fake = Fake::default();
        f(&mut fake.s.lock().unwrap());
        fake
    }
    /// A registered main checkout of the repository at the conventional path.
    fn checked_out(f: impl FnOnce(&mut State)) -> Fake {
        Fake::with(|s| {
            s.nodes.insert(
                p("widget"),
                Node::Git {
                    origin: Some(SSH.into()),
                    linked: false,
                },
            );
            f(s)
        })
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
    fn thread_count(&self) -> usize {
        self.s.lock().unwrap().threads.len()
    }
    fn add_thread(&self, title: &str, id: &str) {
        self.s.lock().unwrap().threads.push(Thread {
            root: p("widget"),
            title: title.into(),
            id: id.into(),
            hidden_reads: 0,
        });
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
    fn path_state(&self, path: &Path) -> Result<PathState, String> {
        match self.s.lock().unwrap().nodes.get(path) {
            None => Ok(PathState::Missing),
            Some(Node::Unreadable) => Err("Permission denied".into()),
            Some(Node::Symlink) => Ok(PathState::Symlink),
            Some(Node::Plain { empty: true }) => Ok(PathState::EmptyDir),
            Some(_) => Ok(PathState::NonEmptyDir),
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
    fn find_threads(&self, root: &Path, title: &str) -> Result<Vec<String>, String> {
        self.log("find".into());
        let mut s = self.s.lock().unwrap();
        let mut found = Vec::new();
        for t in s
            .threads
            .iter_mut()
            .filter(|t| t.root == root && t.title == title)
        {
            if t.hidden_reads > 0 {
                t.hidden_reads -= 1;
            } else {
                found.push(t.id.clone());
            }
        }
        Ok(found)
    }
    fn start_thread(&self, root: &Path, spec: &LaunchSpec) -> Result<String, StartFailure> {
        self.log(format!("start {} {}", spec.base_ref, spec.title));
        let mut s = self.s.lock().unwrap();
        let plan = s.starts.pop_front().unwrap_or(Start::Ok);
        let id = format!("thread-{}", s.threads.len() + 1);
        let mut create = |hidden_reads| {
            s.threads.push(Thread {
                root: root.to_path_buf(),
                title: spec.title.clone(),
                id: id.clone(),
                hidden_reads,
            })
        };
        match plan {
            Start::Ok => {
                create(0);
                Ok(id)
            }
            Start::Refused => Err(StartFailure::NotSubmitted("No thread was created.".into())),
            Start::Lost {
                created,
                hidden_reads,
            } => {
                if created {
                    create(hidden_reads);
                }
                Err(StartFailure::Ambiguous("timed out".into()))
            }
        }
    }
    fn now_rfc3339(&self) -> String {
        "2026-01-01T00:00:00.000Z".into()
    }
    fn sleep(&self, _d: Duration) {}
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(tag: &str) -> TempDir {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "t3-ensure-project-test-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

struct Env {
    ledger: Ledger,
    cfg: Config,
    _dir: TempDir,
}

fn env() -> Env {
    let dir = temp_dir("ledger");
    Env {
        ledger: Ledger::new(dir.0.clone(), Duration::from_secs(5)),
        cfg: Config {
            developer_root: PathBuf::from(ROOT),
            protocol: Protocol::Ssh,
            confirm_attempts: 5,
            confirm_delay: Duration::ZERO,
        },
        _dir: dir,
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

/// The title `ensure` gives request `task-1` for `objective`.
fn marked(objective: &str) -> String {
    format!("{objective} [{}]", launch_marker("task-1"))
}

/// A record left by an earlier run that stopped in `state`.
fn leftover(e: &Env, objective: &str, state: LaunchState) {
    e.ledger
        .write(&LedgerEntry {
            request_id: "task-1".into(),
            canonical_key: KEY.into(),
            request_digest: request_digest(KEY, objective, &req(Some(objective))),
            workspace_root: p("widget").display().to_string(),
            title: marked(objective),
            base_ref: Some("origin/main".into()),
            state,
            submitted_at: Some("2026-01-01T00:00:00.000Z".into()),
            thread_id: None,
        })
        .unwrap();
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
    let fake = Fake::checked_out(|s| {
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
// something else, or when it cannot be inspected.

#[test]
fn wrong_origin_non_git_symlink_and_unreadable_destinations_change_nothing() {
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
        Node::Unreadable,
    ];
    for node in cases {
        let e = env();
        let fake = Fake::with(|s| {
            s.nodes.insert(p("widget"), node.clone());
        });
        let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("do it")));
        assert_eq!(o.status, Status::CheckoutConflict, "{}", o.detail);
        assert_eq!(
            fake.calls("ls-remote") + fake.calls("clone") + fake.calls("add") + fake.calls("start"),
            0,
            "{}",
            o.detail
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
    let fake = Fake::checked_out(|s| s.invisible_reads = 2);
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(None));
    assert_eq!(o.status, Status::Ready, "{}", o.detail);
    assert_eq!(fake.calls("visible"), 3);
    assert_eq!(fake.calls("add"), 1, "never registers twice to confirm");
}

#[test]
fn registration_never_visible_is_reported_not_launched() {
    let e = env();
    let fake = Fake::checked_out(|s| s.invisible_reads = 99);
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("x")));
    assert_eq!(o.status, Status::RegistrationUnconfirmed);
    assert_eq!(fake.calls("visible"), 5);
    assert_eq!(fake.calls("start"), 0);
}

// --- A launch happens at most once per request id.

#[test]
fn repeated_launch_reuses_the_thread_without_any_work() {
    let e = env();
    let fake = Fake::checked_out(|_| {});
    let first = ensure(
        &fake,
        &e.ledger,
        &e.cfg,
        &req(Some("Fix the build\nmore detail")),
    );
    assert_eq!(first.status, Status::Launched, "{}", first.detail);
    let launch = first.launch.unwrap();
    assert_eq!(launch["baseRef"], "origin/main");
    assert_eq!(launch["title"], marked("Fix the build"));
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

/// A request id names one exact launch: reusing it with any other parameter
/// is refused, never answered with the old thread or launched anew.
#[test]
fn a_request_id_reused_with_other_parameters_is_a_conflict() {
    let e = env();
    let fake = Fake::checked_out(|_| {});
    let mut a = req(Some("one"));
    a.request_id = Some("job-1".into());
    assert_eq!(
        ensure(&fake, &e.ledger, &e.cfg, &a).status,
        Status::Launched
    );
    let changes: Vec<Box<dyn Fn(&mut Request)>> = vec![
        Box::new(|r| r.objective = Some("two".into())),
        Box::new(|r| r.title = Some("Another title".into())),
        Box::new(|r| r.base_ref = Some("origin/release".into())),
        Box::new(|r| {
            r.provider = Some("codex".into());
            r.model = Some("gpt".into());
        }),
        Box::new(|r| r.repository = "acme/other".into()),
    ];
    for change in changes {
        let mut b = a.clone();
        change(&mut b);
        let o = ensure(&fake, &e.ledger, &e.cfg, &b);
        assert_eq!(o.status, Status::RequestConflict, "{:?}", b);
    }
    let mut c = req(Some("one"));
    c.request_id = Some("job-2".into());
    assert_eq!(
        ensure(&fake, &e.ledger, &e.cfg, &c).status,
        Status::Launched,
        "a new id launches again on purpose"
    );
    assert_eq!(fake.calls("start"), 2);
}

/// A lost reply whose thread T3 lists (at once, or within the bounded
/// reads) is adopted by its marker; it is never submitted twice.
#[test]
fn a_lost_reply_is_adopted_by_its_marker() {
    for hidden_reads in [0, 4] {
        let e = env();
        let fake = Fake::checked_out(|s| {
            s.starts.push_back(Start::Lost {
                created: true,
                hidden_reads,
            })
        });
        let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
        assert_eq!(o.status, Status::Launched, "{}", o.detail);
        assert_eq!(o.launch.unwrap()["threadId"], "thread-1");
        assert_eq!(fake.calls("find"), hidden_reads as usize + 1);
        let again = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
        assert_eq!(again.status, Status::AlreadyLaunched);
        assert_eq!(fake.calls("start"), 1);
        assert_eq!(fake.thread_count(), 1);
    }
}

/// A thread that T3 lists only after the bounded reads: the first call
/// reports the launch unresolved, a later call adopts it, nothing relaunches.
#[test]
fn a_launch_visible_only_later_is_unresolved_then_adopted() {
    let e = env();
    let fake = Fake::checked_out(|s| {
        s.starts.push_back(Start::Lost {
            created: true,
            hidden_reads: 7,
        })
    });
    let first = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(first.status, Status::LaunchUnresolved, "{}", first.detail);
    assert!(first.status.needs_user());
    assert_eq!(first.launch.unwrap()["title"], marked("objective"));
    let later = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(later.status, Status::AlreadyLaunched, "{}", later.detail);
    assert_eq!(later.launch.unwrap()["action"], "adopted");
    assert_eq!(fake.calls("start"), 1);
    assert_eq!(fake.thread_count(), 1);
}

/// No visible thread is not proof that none was created: an ambiguous
/// launch stays unresolved on every retry and is never submitted again.
#[test]
fn an_ambiguous_launch_with_no_thread_is_never_resubmitted() {
    let e = env();
    let fake = Fake::checked_out(|s| {
        s.starts.push_back(Start::Lost {
            created: false,
            hidden_reads: 0,
        })
    });
    for _ in 0..3 {
        let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
        assert_eq!(o.status, Status::LaunchUnresolved, "{}", o.detail);
    }
    assert_eq!(fake.calls("start"), 1);
}

/// Threads that share the visible title, but not this request's marker
/// (a thread started by hand, another request's launch), are never adopted.
#[test]
fn an_unrelated_same_title_thread_is_never_adopted() {
    let e = env();
    let fake = Fake::checked_out(|s| {
        s.starts.push_back(Start::Lost {
            created: false,
            hidden_reads: 0,
        })
    });
    fake.add_thread("objective", "by-hand");
    fake.add_thread(
        &format!("objective [{}]", launch_marker("job-2")),
        "other-request",
    );
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(o.status, Status::LaunchUnresolved, "{}", o.detail);
    assert_eq!(o.launch.unwrap()["threadId"], serde_json::Value::Null);
}

/// A refusal T3 makes before creating anything reopens the request, so the
/// retry launches exactly one thread.
#[test]
fn a_refusal_before_creation_can_be_retried() {
    let e = env();
    let fake = Fake::checked_out(|s| s.starts.push_back(Start::Refused));
    let first = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(first.status, Status::LaunchFailed, "{}", first.detail);
    assert!(!first.status.needs_user());
    let retry = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(retry.status, Status::Launched, "{}", retry.detail);
    assert_eq!(fake.calls("start"), 2);
    assert_eq!(fake.thread_count(), 1);
}

/// A run that stopped at each point of the launch: after claiming (never
/// submitted), after recording the submission (outcome unknown), and after
/// T3 created the thread but before the ledger recorded it.
#[test]
fn crash_windows_never_duplicate_a_launch() {
    // Claimed, never submitted: launches once.
    let e = env();
    let fake = Fake::checked_out(|_| {});
    leftover(&e, "objective", LaunchState::Claimed);
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(o.status, Status::Launched, "{}", o.detail);
    assert_eq!(fake.calls("start"), 1);

    // Submitted, no thread to be seen: unresolved, nothing submitted.
    let e = env();
    let fake = Fake::checked_out(|_| {});
    leftover(&e, "objective", LaunchState::Submitting);
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(o.status, Status::LaunchUnresolved, "{}", o.detail);
    assert_eq!(fake.calls("start"), 0);

    // Submitted and created: adopted, nothing submitted.
    let e = env();
    let fake = Fake::checked_out(|_| {});
    fake.add_thread(&marked("objective"), "made-before-crash");
    leftover(&e, "objective", LaunchState::Submitting);
    let o = ensure(&fake, &e.ledger, &e.cfg, &req(Some("objective")));
    assert_eq!(o.status, Status::AlreadyLaunched, "{}", o.detail);
    assert_eq!(o.launch.unwrap()["threadId"], "made-before-crash");
    assert_eq!(fake.calls("start"), 0);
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

#[test]
fn a_leftover_staging_clone_is_not_adopted() {
    let e = env();
    let fake = Fake::with(|s| {
        s.nodes.insert(
            p(".t3-ensure-project-widget-4242-18c0ffee-0"),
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

/// Launches that could not be found again are refused before any work: no
/// request id, or a title T3 would cut to its first line (dropping the
/// marker).
#[test]
fn unfindable_launch_requests_do_nothing() {
    let e = env();
    let fake = Fake::default();
    let mut r = req(Some("update dependencies"));
    r.request_id = None;
    assert_eq!(
        ensure(&fake, &e.ledger, &e.cfg, &r).status,
        Status::InvalidRequest
    );
    let mut r = req(Some("update dependencies"));
    r.title = Some("Update\ndependencies".into());
    assert_eq!(
        ensure(&fake, &e.ledger, &e.cfg, &r).status,
        Status::InvalidRequest
    );
    assert!(fake.s.lock().unwrap().calls.is_empty());
}

/// One request id sent for two repositories at once: their locks differ,
/// so only the exclusive claim stands between them. One launches, the
/// other is a conflict.
#[test]
fn one_request_id_for_two_repositories_at_once_launches_once() {
    for _ in 0..20 {
        let e = Arc::new(env());
        let fake = Fake::checked_out(|s| {
            s.nodes.insert(
                p("other"),
                Node::Git {
                    origin: Some("git@github.com:acme/other.git".into()),
                    linked: false,
                },
            );
        });
        let handles: Vec<_> = ["acme/widget", "acme/other"]
            .into_iter()
            .map(|repo| {
                let (e, fake) = (Arc::clone(&e), fake.clone());
                std::thread::spawn(move || {
                    let mut r = req(Some("objective"));
                    r.repository = repo.into();
                    ensure(&fake, &e.ledger, &e.cfg, &r).status
                })
            })
            .collect();
        let mut statuses: Vec<Status> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        statuses.sort_by_key(|s| s.as_str());
        assert_eq!(statuses, vec![Status::Launched, Status::RequestConflict]);
        assert_eq!(fake.calls("start"), 1);
    }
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

// --- The real host: which launch failures are retryable, and what the
// filesystem side does with folders it did not create.

/// Only failures T3 0.1.16's own code reports before creating a thread may
/// be retried; everything else (timeouts, unreachable server, unknown
/// errors) is ambiguous.
#[test]
fn only_pre_creation_launch_failures_are_retryable() {
    for text in [
        "No T3 Code project matches '/dev-root/widget'. Pass a project id or a path inside a project.",
        "Pass a branch, tag, or commit that exists there. No thread was created.",
        "The project was not found.",
        "No running T3 Code server uses /Users/someone/.t3. Start T3 Code, then retry.",
        "This T3 Code server has no t3_thread_launch tool. Update T3 Code, then retry.",
    ] {
        assert!(matches!(classify_start_failure(text), StartFailure::NotSubmitted(_)), "{text}");
    }
    for text in [
        "Could not reach the T3 Code server at http://127.0.0.1:3773. fetch failed",
        "The operation could not be completed.",
        "",
    ] {
        assert!(
            matches!(classify_start_failure(text), StartFailure::Ambiguous(_)),
            "{text}"
        );
    }
}

fn git(args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn names(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn system() -> System {
    System {
        t3: PathBuf::from("/nonexistent/t3"),
        t3_home: PathBuf::from("/nonexistent"),
    }
}

/// A failed clone leaves the parent folder exactly as it found it: its own
/// staging folder is gone, and a folder already there under the name the
/// first version reused (and deleted) is untouched.
#[test]
fn a_failed_clone_leaves_the_folder_as_it_found_it() {
    let parent = temp_dir("clone-fail");
    let old = parent
        .0
        .join(format!(".t3-ensure-project-widget-{}", std::process::id()));
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join("keep"), "keep").unwrap();
    let before = names(&parent.0);
    let missing = parent.0.join("no-such-repository");
    let r = system().clone_into(missing.to_str().unwrap(), &parent.0.join("widget"));
    assert!(r.is_err());
    assert_eq!(names(&parent.0), before, "nothing added, nothing removed");
    assert_eq!(std::fs::read_to_string(old.join("keep")).unwrap(), "keep");
}

/// The staging folder is created exclusively and the clone lands at the
/// destination with nothing left beside it.
#[test]
fn a_clone_goes_through_a_fresh_staging_folder() {
    let parent = temp_dir("clone-ok");
    let source = parent.0.join("source");
    git(&["init", "--quiet", "-b", "main", source.to_str().unwrap()]);
    git(&[
        "-C",
        source.to_str().unwrap(),
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "x",
    ]);
    let a = create_staging(&parent.0, "widget").unwrap();
    let b = create_staging(&parent.0, "widget").unwrap();
    assert_ne!(a, b, "two stagings never share a folder");
    std::fs::remove_dir(&a).unwrap();
    std::fs::remove_dir(&b).unwrap();
    let dest = parent.0.join("widget");
    system()
        .clone_into(source.to_str().unwrap(), &dest)
        .unwrap();
    assert!(dest.join(".git").is_dir());
    assert_eq!(
        names(&parent.0),
        BTreeSet::from(["source".into(), "widget".into()])
    );
}

/// A path that exists but cannot be inspected is an error, not `Missing`
/// (which would let a clone proceed beside it).
#[test]
fn an_uninspectable_path_is_not_missing() {
    use std::os::unix::fs::PermissionsExt;
    let parent = temp_dir("inspect");
    let locked = parent.0.join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::create_dir(locked.join("widget")).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let privileged = std::fs::read_dir(&locked).is_ok();
    let state = system().path_state(&locked.join("widget"));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    if privileged {
        // Running as root: permissions do not apply, nothing to check.
        return;
    }
    assert!(state.is_err(), "{state:?}");
    assert_eq!(
        system().path_state(&parent.0.join("absent")),
        Ok(PathState::Missing)
    );
}
