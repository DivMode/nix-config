use super::*;
use std::{
    os::unix::fs::{symlink, PermissionsExt},
    process::{Child, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

// The argv a rebuild.sh sudo front-end leaves after sudo has split its
// --preserve-env list in place (argc still counts the unsplit 8), followed
// by environment strings.
const SPLIT: &[&str] = &[
    "/usr/bin/sudo",
    "-A",
    "--preserve-env=NIX_CONFIG_LOCAL",
    "NIX_CONFIG_REVISION",
    "SUDO_ASKPASS",
    "/run/current-system/sw/bin/darwin-rebuild",
    "switch",
    "--impure",
    "--flake",
    "path:/src/checkout#host",
    "HOME=/home",
    "PATH=/bin",
];

#[test]
fn rebuild_sudo_argv_is_matched_exactly_in_its_three_forms() {
    let shape = ArgvShape::RebuildSudo;
    check_argv(&shape, 8, &s(SPLIT)).unwrap();
    let intact = s(&[
        "/usr/bin/sudo",
        "-A",
        "--preserve-env=NIX_CONFIG_LOCAL,NIX_CONFIG_REVISION,SUDO_ASKPASS",
        "/run/current-system/sw/bin/darwin-rebuild",
        "switch",
        "--impure",
        "--flake",
        "path:/src/checkout#host",
        "HOME=/h",
    ]);
    check_argv(&shape, 8, &intact).unwrap();
    // The kernel record measured on the live holder: cut after darwin-rebuild.
    let cut = |n: usize| {
        let mut a = s(&SPLIT[..n]);
        a.push(String::new());
        a
    };
    check_argv(&shape, 8, &cut(6)).unwrap();

    let variant = |i: usize, v: &str| {
        let mut a = s(SPLIT);
        a[i] = v.to_string();
        a
    };
    let rejected = [
        (8, variant(0, "/usr/local/bin/sudo")),
        (8, variant(1, "-n")),
        (8, variant(5, "/tmp/darwin-rebuild")),
        (8, variant(6, "build")),
        (8, variant(9, "path:relative#host")),
        (8, variant(9, "path:/src/checkout")),
        (8, variant(2, "--preserve-env=lower")),
        // A cut anywhere but right after darwin-rebuild.
        (8, cut(5)),
        (8, cut(7)),
        // argc says the command had another argument.
        (9, s(SPLIT)),
        (9, cut(6)),
    ];
    for (argc, argv) in rejected {
        assert!(
            check_argv(&shape, argc, &argv).is_err(),
            "accepted {argv:?} argc {argc}"
        );
    }
}

fn sudo_holder() -> Proc {
    Proc {
        pid: 500,
        ppid: 1,
        ruid: 501,
        euid: 0,
        start: "Sat Dec 12 14:58:06 2026".into(),
        zombie: false,
        exe: "/usr/bin/sudo".into(),
        argv: Ok(()),
    }
}

#[test]
fn holder_identity_rejects_each_mismatch() {
    let policy = Policy::rebuild_sudo();
    check_holder(&sudo_holder(), 501, &policy).unwrap();
    type Mutation = fn(&mut Proc);
    let cases: [(&str, Mutation); 5] = [
        ("parent", |p| p.ppid = 77),
        ("effective uid", |p| p.euid = 501),
        ("binary", |p| p.exe = "/bin/sh".into()),
        ("zombie", |p| p.zombie = true),
        ("argv", |p| p.argv = Err("argument 6 differs".into())),
    ];
    for (what, change) in cases {
        let mut p = sudo_holder();
        change(&mut p);
        assert!(
            check_holder(&p, 501, &policy).is_err(),
            "accepted a holder with a different {what}"
        );
    }
    assert!(
        check_holder(&sudo_holder(), 502, &policy).is_err(),
        "accepted another real user"
    );
}

fn row(pid: i32, ppid: i32, stat: &str, command: &str) -> Row {
    Row {
        pid,
        ppid,
        stat: stat.into(),
        command: command.into(),
    }
}

#[test]
fn table_requires_one_zombie_child_and_no_rebuild_or_activation_processes() {
    let policy = Policy::rebuild_sudo();
    let holder = row(
        500,
        1,
        "S",
        "/usr/bin/sudo -A … /run/current-system/sw/bin/darwin-rebuild",
    );
    let zombie = row(501, 500, "Z", "<defunct>");
    let quiet = [holder.clone(), zombie.clone(), row(9, 1, "S", "/bin/zsh")];
    check_children(&quiet, 500).unwrap();
    let unproven = |_: i32| None;
    check_foreign(&quiet, 500, &[600], &policy, &unproven).unwrap();

    for rows in [
        vec![holder.clone()],
        vec![holder.clone(), row(501, 500, "S", "darwin-rebuild switch")],
        vec![
            holder.clone(),
            zombie.clone(),
            row(502, 500, "Z", "<defunct>"),
        ],
    ] {
        assert!(
            check_children(&rows, 500).is_err(),
            "accepted children {rows:?}"
        );
    }

    let running = [
        "bash ./scripts/rebuild.sh",
        "bash scripts/update.sh",
        "/nix/store/x-darwin-system-1/activate",
        "/nix/store/x-home-manager-generation/activate --driver-version 1",
        "/usr/bin/lockf -s 9 rebuild-lock.sh",
    ];
    for command in running {
        let rows = [holder.clone(), zombie.clone(), row(700, 1, "S", command)];
        let e = check_foreign(&rows, 500, &[600], &policy, &unproven).unwrap_err();
        assert!(
            !e.contains(command),
            "a privileged command line leaked: {e}"
        );
        // A rebuild that holds the new path (waiting on the successor) is allowed.
        check_foreign(&rows, 500, &[600, 700], &policy, &unproven).unwrap();
        // The image decides, not argv: only a listed reader is tolerated.
        for (image, tolerated) in [
            ("/bin/bash", false),
            ("/usr/bin/tail.sh", false),
            ("/tmp/usr/bin/tail", false),
            ("/usr/bin/tail", true),
        ] {
            let exe = |p: i32| (p == 700).then(|| image.to_string());
            let found = check_foreign(&rows, 500, &[600], &policy, &exe);
            assert_eq!(found.is_ok(), tolerated, "{command} run by {image}");
        }
    }
    // A command line that claims tail proves nothing.
    let rows = [
        holder,
        zombie,
        row(700, 1, "S", "/usr/bin/tail -f ./scripts/rebuild.sh"),
    ];
    let bash = |p: i32| (p == 700).then(|| "/bin/bash".to_string());
    assert!(check_foreign(&rows, 500, &[600], &policy, &bash).is_err());
    assert!(check_foreign(&rows, 500, &[600], &policy, &unproven).is_err());
}

#[test]
fn procargs_keeps_split_strings_beyond_argc() {
    let mut buf = 3i32.to_ne_bytes().to_vec();
    buf.extend_from_slice(b"/usr/bin/sudo\0\0\0\0/usr/bin/sudo\0--preserve-env=A\0B\0x\0K=V\0");
    let (exe, argc, strings) = parse_procargs(&buf).unwrap();
    assert_eq!((exe.as_str(), argc), ("/usr/bin/sudo", 3));
    assert_eq!(
        strings[..5],
        s(&["/usr/bin/sudo", "--preserve-env=A", "B", "x", "K=V"])
    );
}

#[test]
fn lsof_and_ps_output_parse() {
    assert_eq!(
        parse_lsof("p12\nf9\np3\nf4\nf5\n").unwrap(),
        vec![
            Opener {
                pid: 3,
                fd: "4".into()
            },
            Opener {
                pid: 3,
                fd: "5".into()
            },
            Opener {
                pid: 12,
                fd: "9".into()
            },
        ]
    );
    assert!(parse_lsof("f9\n").is_err());
    assert_eq!(
        parse_ps("  41  1 Ss   /usr/bin/sudo -A x  y\n42 41 Z <defunct>\n").unwrap(),
        vec![
            row(41, 1, "Ss", "/usr/bin/sudo -A x  y"),
            row(42, 41, "Z", "<defunct>")
        ]
    );
}

// ── Integration: real files, real flock, processes the test starts ──────────
//
// Every child is registered with its Fixture the moment it is spawned, and
// the Fixture's Drop stops it by that handle, also when a test panics. Every
// child ends by itself within 30 seconds anyway, and none inherits the test's
// stdout or stderr (a leftover must not hold the runner's output open).

static DIRS: AtomicUsize = AtomicUsize::new(0);

/// Fixture tests run one at a time. Tests are threads of one process, and a
/// child forked by one test holds a copy of every descriptor in the process
/// until it execs, including another test's pin: lsof then reports an extra
/// opener with the pin's descriptor number (seen: two of six parallel runs).
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Fixture {
    dir: PathBuf,
    lock: PathBuf,
    children: std::cell::RefCell<Vec<Child>>,
    // Last, so it is released after Drop has stopped the children.
    _serial: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Only processes this test started, by their recorded handles.
        for c in self.children.get_mut().iter_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    fn new() -> Self {
        // A failed test poisons the mutex; the next one still runs alone.
        let serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "rebuild-lock-recover-test-{}-{}",
            std::process::id(),
            DIRS.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let lock = dir.join("rebuild.lock");
        fs::write(&lock, "").unwrap();
        fs::set_permissions(&lock, fs::Permissions::from_mode(0o640)).unwrap();
        Fixture {
            dir,
            lock,
            children: std::cell::RefCell::new(Vec::new()),
            _serial: serial,
        }
    }

    /// `bash -c script fixture args…`, quiet, registered at once.
    fn bash(&self, script: &str, args: &[&Path]) -> i32 {
        let child = Command::new("/bin/bash")
            .arg("-c")
            .arg(script)
            .arg("fixture")
            .args(args)
            .env("LK", &self.lock)
            .env("DIR", &self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        self.children.borrow_mut().push(child);
        pid
    }

    /// Stop one registered child by its handle.
    fn stop(&self, pid: i32) {
        let mut children = self.children.borrow_mut();
        let i = children
            .iter()
            .position(|c| c.id() as i32 == pid)
            .expect("a registered child");
        let mut c = children.remove(i);
        c.kill().unwrap();
        c.wait().unwrap();
    }

    /// A stand-in for the orphaned front-end: holds the lock on descriptor 9,
    /// then becomes /bin/sleep with one unreaped (zombie) child.
    fn holder(&self) -> i32 {
        let pid = self.bash(
            r#"exec 9>>"$LK" && /usr/bin/lockf -s 9 && { /bin/sleep 0.2 9>&- & exec /bin/sleep 30; }"#,
            &[],
        );
        wait_until(|| {
            let system = System { privileged: false };
            system
                .table()
                .unwrap()
                .iter()
                .any(|r| r.ppid == pid && r.stat.starts_with('Z'))
                && system
                    .process(pid, &ArgvShape::Exact(s(&["/bin/sleep", "30"])))
                    .map(|p| p.exe == "/bin/sleep")
                    .unwrap_or(false)
        });
        pid
    }

    /// Start a process whose command line names `<dir>/rebuild.sh` (so it
    /// carries the marker), in the given role, and wait until it is in place.
    /// Each ends by itself within 30 seconds.
    fn start(&self, role: Role) -> i32 {
        let named = self.dir.join("rebuild.sh");
        let (script, pid) = match role {
            Role::Script | Role::ScriptHoldingLock | Role::DisguisedScript => {
                fs::write(&named, "/bin/sleep 30; :\n").unwrap();
                let script = match role {
                    Role::Script => r#"exec /bin/bash "$1""#,
                    Role::ScriptHoldingLock => r#"exec 9>>"$LK"; exec /bin/bash "$1""#,
                    _ => r#"exec -a /usr/bin/tail /bin/bash "$1""#,
                };
                (true, self.bash(script, &[named.as_path()]))
            }
            Role::Tail | Role::TailHoldingLock => {
                let made = Command::new("/usr/bin/mkfifo")
                    .arg(&named)
                    .stdin(Stdio::null())
                    .status()
                    .unwrap();
                assert!(made.success());
                // The writer gets the path from the environment, so its own
                // command line carries no marker; tail reads to EOF, when
                // the writer's sleep ends.
                self.bash(r#"exec /bin/sleep 30 >"$DIR/rebuild.sh""#, &[]);
                let script = match role {
                    Role::Tail => r#"exec /usr/bin/tail "$1""#,
                    _ => r#"exec 9>>"$LK"; exec /usr/bin/tail "$1""#,
                };
                (false, self.bash(script, &[named.as_path()]))
            }
        };
        let system = System { privileged: false };
        let want = if script { "/bin/bash" } else { "/usr/bin/tail" };
        let shown = if role == Role::DisguisedScript {
            "/usr/bin/tail "
        } else {
            want
        };
        wait_until(|| {
            system.executable(pid).as_deref() == Some(want)
                && system.table().unwrap().iter().any(|r| {
                    r.pid == pid
                        && r.command.starts_with(shown)
                        && r.command.ends_with(&*named.to_string_lossy())
                })
                && (!role.holds_lock()
                    || system
                        .openers(&self.lock)
                        .unwrap()
                        .iter()
                        .any(|o| o.pid == pid))
        });
        pid
    }

    fn policy(&self) -> Policy {
        Policy {
            exe: "/bin/sleep".into(),
            euid: uid(),
            ppid: std::process::id() as i32,
            argv: ArgvShape::Exact(s(&["/bin/sleep", "30"])),
            fd: "9".into(),
            // With the separator, so directory -1 does not match -10.
            markers: vec![format!("{}/", self.dir.display())],
            readers: vec!["/usr/bin/tail".into()],
        }
    }

    fn plan<'a>(&self, holder: i32, evidence: &'a dyn Evidence, apply: bool) -> Plan<'a> {
        Plan {
            lock: self.lock.clone(),
            holder,
            policy: self.policy(),
            evidence,
            uid: uid(),
            apply,
            poll: Duration::from_millis(50),
            hold_limit: Some(2),
            fail_at: FailAt::None,
        }
    }

    /// The directory's names, the lock's inode and mode: what "unchanged" means.
    fn state(&self) -> (Vec<String>, u64, u32) {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| !n.ends_with(".recovery"))
            .collect();
        names.sort();
        let m = fs::symlink_metadata(&self.lock).unwrap();
        (names, m.ino(), m.mode() & 0o7777)
    }
}

fn uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { libc::getuid() }
}

fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "fixture never became ready");
        thread::sleep(Duration::from_millis(20));
    }
}

fn lock_is_free(path: &Path) -> bool {
    Command::new("/usr/bin/lockf")
        .args(["-k", "-s", "-t", "0"])
        .arg(path)
        .arg("/usr/bin/true")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn recovers_onto_a_new_inode_and_keeps_the_old_one_fenced_and_held() {
    let f = Fixture::new();
    let holder = f.holder();
    let old = fs::metadata(&f.lock).unwrap().ino();
    let system = System { privileged: false };

    let outcome = f.plan(holder, &system, true).run().unwrap();

    let Outcome::Recovered { stale } = outcome else {
        panic!("{outcome:?}")
    };
    let new = fs::symlink_metadata(&f.lock).unwrap();
    assert_ne!(new.ino(), old);
    assert_eq!(
        new.mode() & 0o7777,
        0o640,
        "the successor keeps the original mode"
    );
    assert!(lock_is_free(&f.lock), "the new lock is released");
    let kept = fs::symlink_metadata(&stale).unwrap();
    assert_eq!(
        (kept.ino(), kept.mode() & 0o7777, kept.nlink()),
        (old, 0, 1)
    );
    assert_eq!(
        system.openers(&stale).unwrap(),
        vec![Opener {
            pid: holder,
            fd: "9".into()
        }],
        "the holder still has the old inode, and nothing else does"
    );
    let (names, _, _) = f.state();
    assert!(
        !names.iter().any(|n| n.ends_with(".successor")),
        "{names:?}"
    );
}

#[test]
fn check_only_and_a_free_lock_change_nothing() {
    let f = Fixture::new();
    let system = System { privileged: false };
    let before = f.state();
    assert_eq!(f.plan(4242, &system, true).run().unwrap(), Outcome::NotHeld);
    assert_eq!(f.state(), before);

    let holder = f.holder();
    assert_eq!(
        f.plan(holder, &system, false).run().unwrap(),
        Outcome::Eligible
    );
    assert_eq!(f.state(), before);
    assert!(!lock_is_free(&f.lock));
}

#[test]
fn refuses_while_another_client_has_the_old_inode_open() {
    let f = Fixture::new();
    let holder = f.holder();
    // An old-code client that opened the lock and waits on it (until the
    // holder's 30 seconds end). Its command line carries no marker, so only
    // the opener check can catch it.
    let waiter = f.bash(r#"exec 9>>"$LK"; exec /usr/bin/lockf -s 9"#, &[]);
    let system = System { privileged: false };
    wait_until(|| {
        system
            .openers(&f.lock)
            .unwrap()
            .iter()
            .any(|o| o.pid == waiter)
    });
    let before = f.state();

    let e = f.plan(holder, &system, true).run().unwrap_err();
    assert!(e.contains("old lock inode"), "{e}");
    assert_eq!(f.state(), before);
}

/// A process whose command line names a rebuild script, by what it really is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Role {
    /// bash running the script.
    Script,
    /// The same, with the lock open on descriptor 9.
    ScriptHoldingLock,
    /// bash running the script with argv[0] set to /usr/bin/tail.
    DisguisedScript,
    /// /usr/bin/tail reading a file of that name.
    Tail,
    /// The same, with the lock open on descriptor 9.
    TailHoldingLock,
}

impl Role {
    const ALL: [Role; 5] = [
        Role::Script,
        Role::ScriptHoldingLock,
        Role::DisguisedScript,
        Role::Tail,
        Role::TailHoldingLock,
    ];
    fn holds_lock(self) -> bool {
        matches!(self, Role::ScriptHoldingLock | Role::TailHoldingLock)
    }
}

#[test]
fn before_the_swap_only_a_proven_reader_without_the_lock_is_tolerated() {
    for role in Role::ALL {
        let f = Fixture::new();
        let holder = f.holder();
        f.start(role);
        let system = System { privileged: false };
        let before = f.state();

        let outcome = f.plan(holder, &system, true).run();
        let refusal = match role {
            Role::Tail => None,
            Role::Script | Role::DisguisedScript => Some("rebuild or activation processes"),
            Role::ScriptHoldingLock | Role::TailHoldingLock => Some("old lock inode"),
        };
        match (refusal, outcome) {
            (None, Ok(Outcome::Recovered { .. })) => {}
            (Some(why), Err(e)) if e.contains(why) => assert_eq!(f.state(), before, "{role:?}"),
            (_, other) => panic!("{role:?}: {other:?}"),
        }
    }
}

#[test]
fn a_failure_before_the_swap_restores_the_original_state() {
    for fail_at in [
        FailAt::AfterFence,
        FailAt::AfterLink,
        FailAt::PanicAfterLink,
    ] {
        let f = Fixture::new();
        let holder = f.holder();
        let system = System { privileged: false };
        let before = f.state();
        let mut plan = f.plan(holder, &system, true);
        plan.fail_at = fail_at;

        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| plan.run()));
        match (fail_at, outcome) {
            (FailAt::PanicAfterLink, Err(_)) => {}
            (_, Ok(Err(e))) => assert!(e.contains("rolled back"), "{e}"),
            (_, other) => panic!("{fail_at:?}: {other:?}"),
        }
        assert_eq!(f.state(), before, "{fail_at:?}");
        assert!(
            !lock_is_free(&f.lock),
            "the holder still holds the original inode"
        );
    }
}

#[test]
fn refuses_concurrent_or_leftover_recoveries() {
    let f = Fixture::new();
    let holder = f.holder();
    let system = System { privileged: false };
    let recovery = File::create(sibling(&f.lock, ".recovery")).unwrap();
    flock(&recovery, libc::LOCK_EX).unwrap();
    let before = f.state();
    let e = f.plan(holder, &system, true).run().unwrap_err();
    assert!(e.contains("another recovery"), "{e}");
    assert_eq!(f.state(), before);
    drop(recovery);

    fs::write(sibling(&f.lock, ".successor"), "").unwrap();
    let before = f.state();
    let e = f.plan(holder, &system, true).run().unwrap_err();
    assert!(e.contains("interrupted recovery"), "{e}");
    assert_eq!(f.state(), before);
}

#[test]
fn refuses_a_symlinked_or_multiply_linked_lock() {
    let f = Fixture::new();
    let holder = f.holder();
    let system = System { privileged: false };

    let extra = f.dir.join("extra-link");
    fs::hard_link(&f.lock, &extra).unwrap();
    assert!(f
        .plan(holder, &system, true)
        .run()
        .unwrap_err()
        .contains("one link"));
    fs::remove_file(&extra).unwrap();

    let real = f.dir.join("real.lock");
    fs::rename(&f.lock, &real).unwrap();
    symlink(&real, &f.lock).unwrap();
    let before = f.state();
    assert!(f
        .plan(holder, &system, true)
        .run()
        .unwrap_err()
        .contains("not a regular file"));
    assert_eq!(f.state(), before);
}

type Action<'a> = Box<dyn FnOnce() + 'a>;

/// Evidence that watches the release step. Every time the stale name is
/// examined (only after the swap), it first runs `action` once, then proves
/// the successor is still held: an independent non-blocking lock attempt on
/// the path must meet contention. `extra_stale_opener` reports one more
/// opener of the old inode, as a process that had it open would appear.
struct Probe<'a> {
    inner: &'a System,
    lock: PathBuf,
    action: std::cell::RefCell<Option<Action<'a>>>,
    extra_stale_opener: bool,
    held_checks: std::cell::Cell<u32>,
}

impl<'a> Probe<'a> {
    fn new(
        inner: &'a System,
        lock: &Path,
        action: Option<Action<'a>>,
        extra_stale_opener: bool,
    ) -> Self {
        Probe {
            inner,
            lock: lock.to_path_buf(),
            action: std::cell::RefCell::new(action),
            extra_stale_opener,
            held_checks: std::cell::Cell::new(0),
        }
    }
}

impl Evidence for Probe<'_> {
    fn openers(&self, path: &Path) -> Result<Vec<Opener>, String> {
        let stale = path.to_string_lossy().contains(".stale-");
        if stale {
            let action = self.action.borrow_mut().take();
            if let Some(action) = action {
                action();
            }
            assert!(
                !lock_is_free(&self.lock),
                "the successor was released while the evidence was being checked"
            );
            self.held_checks.set(self.held_checks.get() + 1);
        }
        let mut found = self.inner.openers(path)?;
        if stale && self.extra_stale_opener {
            found.push(Opener {
                pid: 1,
                fd: "3".into(),
            });
            found.sort();
        }
        Ok(found)
    }
    fn process(&self, pid: i32, shape: &ArgvShape) -> Result<Proc, String> {
        self.inner.process(pid, shape)
    }
    fn table(&self) -> Result<Vec<Row>, String> {
        self.inner.table()
    }
    fn executable(&self, pid: i32) -> Option<String> {
        self.inner.executable(pid)
    }
}

#[test]
fn keeps_holding_the_new_lock_while_the_stale_inode_has_an_unexpected_opener() {
    let f = Fixture::new();
    let holder = f.holder();
    let system = System { privileged: false };
    let probe = Probe::new(&system, &f.lock, None, true);
    let old = fs::metadata(&f.lock).unwrap().ino();

    let mut plan = f.plan(holder, &probe, true);
    plan.hold_limit = Some(3);
    let e = plan.run().unwrap_err();
    assert!(e.contains("unclean after the swap"), "{e}");
    assert_eq!(
        probe.held_checks.get(),
        3,
        "held through every unclean check"
    );
    // The swap stands (no rollback onto the old inode).
    assert_ne!(fs::symlink_metadata(&f.lock).unwrap().ino(), old);
}

/// After the swap the path names the successor, so a process that opens it
/// holds the new lock and serialises behind this tool: tolerated whatever it
/// runs. One that does not open it is tolerated only as a proven reader.
#[test]
fn after_the_swap_a_rebuild_process_keeps_the_successor_held_unless_it_waits_on_it() {
    for role in Role::ALL {
        let f = Fixture::new();
        let holder = f.holder();
        let system = System { privileged: false };
        let probe = Probe::new(
            &system,
            &f.lock,
            Some(Box::new(|| {
                f.start(role);
            })),
            false,
        );

        let mut plan = f.plan(holder, &probe, true);
        plan.hold_limit = Some(2);
        let outcome = plan.run();
        match role {
            Role::Script | Role::DisguisedScript => {
                let Err(e) = outcome else {
                    panic!("{role:?}: {outcome:?}")
                };
                assert!(
                    e.contains("rebuild or activation processes"),
                    "{role:?}: {e}"
                );
                assert_eq!(
                    probe.held_checks.get(),
                    2,
                    "{role:?}: held through every check"
                );
            }
            Role::ScriptHoldingLock | Role::Tail | Role::TailHoldingLock => {
                assert!(
                    matches!(outcome, Ok(Outcome::Recovered { .. })),
                    "{role:?}: {outcome:?}"
                );
            }
        }
    }
}

#[test]
fn a_rebuild_that_opens_the_path_after_the_swap_waits_on_the_successor_and_gets_it() {
    let f = Fixture::new();
    let holder = f.holder();
    let system = System { privileged: false };
    // Its command line names a rebuild.sh, so only its hold on the new path
    // makes it acceptable.
    let script = f.dir.join("rebuild.sh");
    let waiter = std::cell::Cell::new(0);
    let probe = Probe::new(
        &system,
        &f.lock,
        Some(Box::new(|| {
            let pid = f.bash(
                r#"exec 9>>"$LK"; /usr/bin/lockf -s -t 30 9 && exec /bin/sleep 30"#,
                &[script.as_path()],
            );
            waiter.set(pid);
            wait_until(|| {
                system
                    .openers(&f.lock)
                    .unwrap()
                    .iter()
                    .any(|o| o.pid == pid)
            });
        })),
        false,
    );

    let outcome = f.plan(holder, &probe, true).run();
    assert!(
        matches!(outcome, Ok(Outcome::Recovered { .. })),
        "{outcome:?}"
    );
    assert!(probe.held_checks.get() >= 1);
    // After the release the waiting client acquires the new lock and is its
    // only holder (its lockf child exits once it has the lock).
    let waiter = waiter.get();
    wait_until(|| {
        system.openers(&f.lock).unwrap()
            == vec![Opener {
                pid: waiter,
                fd: "9".into(),
            }]
    });
    assert!(!lock_is_free(&f.lock));
}

#[test]
fn the_holder_exiting_after_the_swap_still_recovers() {
    let f = Fixture::new();
    let holder = f.holder();
    let system = System { privileged: false };
    let probe = Probe::new(&system, &f.lock, Some(Box::new(|| f.stop(holder))), false);

    let outcome = f.plan(holder, &probe, true).run();
    let Ok(Outcome::Recovered { stale }) = outcome else {
        panic!("{outcome:?}")
    };
    assert!(system.openers(&stale).unwrap().is_empty());
    assert!(lock_is_free(&f.lock));
}
