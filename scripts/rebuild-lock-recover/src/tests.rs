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
fn table_requires_one_zombie_child_and_no_rebuild_processes() {
    let policy = Policy::rebuild_sudo();
    let holder = row(
        500,
        1,
        "S",
        "/usr/bin/sudo -A … /run/current-system/sw/bin/darwin-rebuild",
    );
    let zombie = row(501, 500, "Z", "<defunct>");
    check_table(
        &[holder.clone(), zombie.clone(), row(9, 1, "S", "/bin/zsh")],
        500,
        600,
        &policy,
    )
    .unwrap();

    let refused = [
        vec![holder.clone()],
        vec![holder.clone(), row(501, 500, "S", "darwin-rebuild switch")],
        vec![
            holder.clone(),
            zombie.clone(),
            row(502, 500, "Z", "<defunct>"),
        ],
        vec![
            holder.clone(),
            zombie.clone(),
            row(700, 1, "S", "bash ./scripts/rebuild.sh"),
        ],
        vec![
            holder.clone(),
            zombie.clone(),
            row(701, 1, "S", "bash scripts/update.sh"),
        ],
        vec![
            holder.clone(),
            zombie.clone(),
            row(702, 1, "Ss", "/nix/store/x-darwin-system-1/activate"),
        ],
        vec![
            holder.clone(),
            zombie.clone(),
            row(703, 1, "S", "/usr/bin/lockf -s 9 rebuild-lock.sh"),
        ],
    ];
    for rows in refused {
        assert!(
            check_table(&rows, 500, 600, &policy).is_err(),
            "accepted {rows:?}"
        );
    }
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

static DIRS: AtomicUsize = AtomicUsize::new(0);

/// Fixture tests run one at a time. Tests are threads of one process, and a
/// child forked by one test holds a copy of every descriptor in the process
/// until it execs, including another test's pin: lsof then reports an extra
/// opener with the pin's descriptor number (seen: two of six parallel runs).
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Fixture {
    dir: PathBuf,
    lock: PathBuf,
    children: Vec<Child>,
    // Last, so it is released after Drop has stopped the children.
    _serial: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Only processes this test started, by their recorded handles.
        for c in &mut self.children {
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
            children: Vec::new(),
            _serial: serial,
        }
    }

    fn spawn(&mut self, script: &str, args: &[&Path]) -> i32 {
        let child = Command::new("/bin/bash")
            .arg("-c")
            .arg(script)
            .arg("fixture")
            .args(args)
            .env("LK", &self.lock)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        self.children.push(child);
        pid
    }

    /// A stand-in for the orphaned front-end: holds the lock on descriptor 9,
    /// then becomes /bin/sleep with one unreaped (zombie) child.
    fn holder(&mut self) -> i32 {
        let pid = self.spawn(
            r#"exec 9>>"$LK" && /usr/bin/lockf -s 9 && { /bin/sleep 0.2 9>&- & exec /bin/sleep 30; }"#,
            &[],
        );
        wait_until(|| {
            let rows = System { privileged: false }.table().unwrap();
            rows.iter()
                .any(|r| r.ppid == pid && r.stat.starts_with('Z'))
                && System { privileged: false }
                    .process(pid, &ArgvShape::Exact(s(&["/bin/sleep", "30"])))
                    .map(|p| p.exe == "/bin/sleep")
                    .unwrap_or(false)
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
        .status()
        .unwrap()
        .success()
}

#[test]
fn recovers_onto_a_new_inode_and_keeps_the_old_one_fenced_and_held() {
    let mut f = Fixture::new();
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
    let mut f = Fixture::new();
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
    let mut f = Fixture::new();
    let holder = f.holder();
    // An old-code client that opened the lock and waits on it. Its command
    // line carries no marker, so only the opener check can catch it.
    let waiter = f.spawn(r#"exec 9>>"$LK"; exec /usr/bin/lockf -s 9"#, &[]);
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

#[test]
fn refuses_while_a_rebuild_process_runs() {
    let mut f = Fixture::new();
    let holder = f.holder();
    // One process (no child to outlive it) whose command names a rebuild.sh.
    let script = f.dir.join("rebuild.sh");
    fs::write(&script, "").unwrap();
    let runner = f.spawn(r#"exec /usr/bin/tail -f "$1""#, &[script.as_path()]);
    let system = System { privileged: false };
    wait_until(|| system.table().unwrap().iter().any(|r| r.pid == runner));
    let before = f.state();

    let e = f.plan(holder, &system, true).run().unwrap_err();
    assert!(e.contains("rebuild or activation processes"), "{e}");
    assert_eq!(f.state(), before);
}

#[test]
fn a_failure_before_the_swap_restores_the_original_state() {
    for fail_at in [FailAt::AfterFence, FailAt::AfterLink] {
        let mut f = Fixture::new();
        let holder = f.holder();
        let system = System { privileged: false };
        let before = f.state();
        let mut plan = f.plan(holder, &system, true);
        plan.fail_at = fail_at;

        let e = plan.run().unwrap_err();
        assert!(e.contains("rolled back"), "{e}");
        assert_eq!(f.state(), before, "{fail_at:?}");
        assert!(
            !lock_is_free(&f.lock),
            "the holder still holds the original inode"
        );
    }
}

#[test]
fn refuses_concurrent_or_leftover_recoveries() {
    let mut f = Fixture::new();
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
    let mut f = Fixture::new();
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

/// Reports one extra opener of the stale inode, as a process that opened it
/// during the swap would appear.
struct StaleGainsOpener<'a>(&'a System);

impl Evidence for StaleGainsOpener<'_> {
    fn openers(&self, path: &Path) -> Result<Vec<Opener>, String> {
        let mut found = self.0.openers(path)?;
        if path.to_string_lossy().contains(".stale-") {
            found.push(Opener {
                pid: 1,
                fd: "3".into(),
            });
            found.sort();
        }
        Ok(found)
    }
    fn process(&self, pid: i32, shape: &ArgvShape) -> Result<Proc, String> {
        self.0.process(pid, shape)
    }
    fn table(&self) -> Result<Vec<Row>, String> {
        self.0.table()
    }
}

#[test]
fn keeps_holding_the_new_lock_while_the_stale_inode_has_an_unexpected_opener() {
    let mut f = Fixture::new();
    let holder = f.holder();
    let system = System { privileged: false };
    let evidence = StaleGainsOpener(&system);
    let old = fs::metadata(&f.lock).unwrap().ino();

    let mut plan = f.plan(holder, &evidence, true);
    plan.hold_limit = Some(3);
    let e = plan.run().unwrap_err();
    assert!(e.contains("unclean after the swap"), "{e}");
    // The swap stands (no rollback onto the old inode).
    assert_ne!(fs::symlink_metadata(&f.lock).unwrap().ino(), old);
}

/// Runs `action` once, the first time the stale name is examined: that is,
/// just after the swap and before the release.
type Action<'a> = Box<dyn FnOnce() + 'a>;

struct OnSwap<'a> {
    inner: &'a System,
    action: std::cell::RefCell<Option<Action<'a>>>,
}

impl Evidence for OnSwap<'_> {
    fn openers(&self, path: &Path) -> Result<Vec<Opener>, String> {
        if path.to_string_lossy().contains(".stale-") {
            if let Some(action) = self.action.borrow_mut().take() {
                action();
            }
        }
        self.inner.openers(path)
    }
    fn process(&self, pid: i32, shape: &ArgvShape) -> Result<Proc, String> {
        self.inner.process(pid, shape)
    }
    fn table(&self) -> Result<Vec<Row>, String> {
        self.inner.table()
    }
}

#[test]
fn a_rebuild_that_opens_the_path_after_the_swap_waits_on_the_successor_and_gets_it() {
    let mut f = Fixture::new();
    let holder = f.holder();
    let system = System { privileged: false };
    let lock = f.lock.clone();
    let mut client = Command::new("/bin/bash");
    client
        .arg("-c")
        .arg(r#"exec 9>>"$LK"; /usr/bin/lockf -s 9 && exec /bin/sleep 30"#)
        .env("LK", &lock);
    let started = std::cell::RefCell::new(None);
    let evidence = OnSwap {
        inner: &system,
        action: std::cell::RefCell::new(Some(Box::new(|| {
            let child = client.spawn().unwrap();
            let pid = child.id() as i32;
            *started.borrow_mut() = Some(child);
            wait_until(|| system.openers(&lock).unwrap().iter().any(|o| o.pid == pid));
        }))),
    };

    let outcome = f.plan(holder, &evidence, true).run();
    drop(evidence);
    let child = started
        .into_inner()
        .expect("the client started during the swap");
    let waiter = child.id() as i32;
    f.children.push(child);
    assert!(
        matches!(outcome, Ok(Outcome::Recovered { .. })),
        "{outcome:?}"
    );
    // After the release the waiting client acquires the new lock.
    wait_until(|| !lock_is_free(&f.lock));
    assert_eq!(
        system.openers(&f.lock).unwrap(),
        vec![Opener {
            pid: waiter,
            fd: "9".into()
        }]
    );
}

#[test]
fn the_holder_exiting_after_the_swap_still_recovers() {
    let mut f = Fixture::new();
    let holder = f.holder();
    let mut holder_child = f.children.remove(0);
    let system = System { privileged: false };
    let evidence = OnSwap {
        inner: &system,
        action: std::cell::RefCell::new(Some(Box::new(move || {
            // The test's own process, by its recorded handle.
            holder_child.kill().unwrap();
            holder_child.wait().unwrap();
        }))),
    };

    let outcome = f.plan(holder, &evidence, true).run();
    let Ok(Outcome::Recovered { stale }) = outcome else {
        panic!("{outcome:?}")
    };
    assert!(system.openers(&stale).unwrap().is_empty());
    assert!(lock_is_free(&f.lock));
}
