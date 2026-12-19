use std::env;
use std::fs::{self, File};
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const SWITCH: &[&str] = &["--expect-live", "generation", "switch"];

struct Fixture(PathBuf);

impl Fixture {
    fn new(body: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = env::temp_dir().join(format!(
            "activation-guard-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let fixture = Self(dir);
        fs::create_dir(fixture.0.join("generation")).unwrap();
        symlink("generation", fixture.0.join("live")).unwrap();
        let fake = fixture.0.join("fake");
        fs::write(
            &fake,
            format!("#!/bin/sh\nset -eu\nprintf '%s\\n' \"$@\" >> calls\n{body}\n"),
        )
        .unwrap();
        fs::set_permissions(fake, fs::Permissions::from_mode(0o700)).unwrap();
        // `nix flake metadata` prints metadata.json; the GitHub API answers
        // from api/<path with / and . as _>, and fails (curl -f) otherwise.
        for (name, body) in [
            ("nix", "printf '%s\\n' \"$@\" >> nix-calls\ncat metadata.json"),
            (
                "curl",
                "for url; do :; done\n\
                 key=$(printf %s \"$url\" | sed 's|^https://api.github.com/repos/o/r/||; s|[/.]|_|g')\n\
                 [ -f \"api/$key\" ] || exit 22\ncat \"api/$key\"",
            ),
        ] {
            let path = fixture.0.join(name);
            fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::create_dir(fixture.0.join("api")).unwrap();
        fixture
    }

    /// The live system was built from `live`; the flake resolves to `new`.
    fn github(&self, live: &str, new: &str) {
        fs::write(
            self.0.join("generation/darwin-version.json"),
            format!(r#"{{"configurationRevision":"{live}"}}"#),
        )
        .unwrap();
        fs::write(
            self.0.join("metadata.json"),
            format!(r#"{{"locked":{{"type":"github","owner":"o","repo":"r","rev":"{new}"}}}}"#),
        )
        .unwrap();
    }

    fn api(&self, path: &str, body: &str) {
        fs::write(self.0.join("api").join(path.replace(['/', '.'], "_")), body).unwrap();
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.0.join("calls")).unwrap()
    }

    fn start(&self, args: &[&str]) -> Guard {
        Guard(
            Command::new(env!("CARGO_BIN_EXE_nix-config-activation-guard"))
                .current_dir(&self.0)
                .args(["lock", "live", "./nix", "./curl", "./fake"])
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    fn refused(&self, args: &[&str], code: i32) {
        assert_eq!(self.start(args).exit_code(), code);
        assert!(!self.0.join("calls").exists());
    }

    fn hold_lock(&self) -> File {
        let lock = File::create_new(self.0.join("lock")).unwrap();
        lock.try_lock().unwrap();
        lock
    }

    fn assert_unlocked(&self) {
        File::open(self.0.join("lock")).unwrap().try_lock().unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Guard(Child);

impl Guard {
    fn exit_code(mut self) -> i32 {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status.code().expect("guard killed by signal");
            }
            assert!(Instant::now() < deadline, "guard did not exit");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const LIVE: &str = "1111111111111111111111111111111111111111";
const NEW: &str = "2222222222222222222222222222222222222222";
const MERGE: &str = "3333333333333333333333333333333333333333";
const FLAKE: &[&str] = &["switch", "--flake", "github:o/r#host"];

#[test]
fn refuses_unchecked_activation_without_a_flake_or_for_a_rollback() {
    let fixture = Fixture::new("exit 0");
    for action in [
        "switch",
        "activate",
        "--rollback",
        "--switch-generation",
        "-G",
    ] {
        fixture.refused(&["--impure", action], 64);
    }
    fixture.refused(&["switch", "--expect-live", "generation"], 64);
    fixture.refused(&["switch", "--flake"], 64);
    fixture.refused(&["switch", "--flake", "--impure"], 64);
}

/// darwin-rebuild keeps the last action and the last --flake, so either
/// could replace the commit the guard checked.
#[test]
fn refuses_a_second_flake_or_a_trailing_rollback() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, NEW);
    fixture.api(&format!("compare/{LIVE}...{NEW}"), r#"{"status":"ahead"}"#);
    fixture.refused(&["switch", "--flake", "github:o/r#host", "--flake", "path:/x#host"], 64);
    for rollback in ["--rollback", "-G", "--switch-generation"] {
        fixture.refused(&["switch", "--flake", "github:o/r#host", rollback], 64);
    }
}

#[test]
fn pins_the_resolved_commit_when_it_contains_the_live_one() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, NEW);
    fixture.api(&format!("compare/{LIVE}...{NEW}"), r#"{"status":"ahead"}"#);
    assert_eq!(fixture.start(FLAKE).exit_code(), 0);
    assert_eq!(
        fixture.calls(),
        format!("switch\n--flake\ngithub:o/r/{NEW}#host\n")
    );
    let resolved = fs::read_to_string(fixture.0.join("nix-calls")).unwrap();
    assert!(resolved.contains("--refresh\ngithub:o/r\n"), "{resolved}");
    fixture.assert_unlocked();
}

#[test]
fn reactivating_the_live_commit_needs_no_github_call() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, LIVE);
    assert_eq!(fixture.start(FLAKE).exit_code(), 0);
    assert_eq!(fixture.calls(), format!("switch\n--flake\ngithub:o/r/{LIVE}#host\n"));
}

#[test]
fn refuses_a_commit_that_would_undo_the_live_one() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, NEW);
    fixture.api(&format!("compare/{LIVE}...{NEW}"), r#"{"status":"diverged"}"#);
    fixture.api(&format!("commits/{LIVE}/pulls"), "[]");
    fixture.refused(FLAKE, 65);
    fixture.assert_unlocked();
}

#[test]
fn accepts_main_after_the_live_branch_was_squash_merged() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, NEW);
    fixture.api(&format!("compare/{LIVE}...{NEW}"), r#"{"status":"diverged"}"#);
    let pulls = format!(
        r#"[{{"merged_at":null,"base":{{"ref":"main"}},"merge_commit_sha":"{NEW}"}},
            {{"merged_at":"2026-12-19T00:00:00Z","base":{{"ref":"main"}},"merge_commit_sha":"{MERGE}"}}]"#
    );
    fixture.api(&format!("commits/{LIVE}/pulls"), &pulls);
    fixture.api(&format!("compare/{MERGE}...{NEW}"), r#"{"status":"ahead"}"#);
    assert_eq!(fixture.start(FLAKE).exit_code(), 0);

    // A main from before that merge would still undo it.
    fixture.api(&format!("compare/{MERGE}...{NEW}"), r#"{"status":"behind"}"#);
    assert_eq!(fixture.start(FLAKE).exit_code(), 65);
    assert_eq!(fixture.calls().lines().count(), 3, "only the first ran");
}

#[test]
fn fails_closed_when_github_cannot_answer() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, NEW);
    fixture.refused(FLAKE, 75);
    fixture.assert_unlocked();
}

#[test]
fn refuses_a_live_system_built_from_uncommitted_work() {
    let fixture = Fixture::new("exit 0");
    fixture.github(&format!("{LIVE}-dirty"), NEW);
    fixture.refused(FLAKE, 65);
}

#[test]
fn refuses_a_reference_that_names_no_github_commit() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, NEW);
    fs::write(fixture.0.join("metadata.json"), r#"{"locked":{"type":"path","path":"/x"}}"#).unwrap();
    fixture.refused(&["switch", "--flake", "path:/x#host"], 64);
}

#[test]
fn replace_live_skips_the_check_and_never_reaches_darwin_rebuild() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, NEW);
    assert_eq!(
        fixture
            .start(&["switch", "--replace-live", "--flake", "github:o/r#host"])
            .exit_code(),
        0
    );
    assert_eq!(fixture.calls(), format!("switch\n--flake\ngithub:o/r/{NEW}#host\n"));
    assert_eq!(fixture.start(&["--rollback", "--replace-live"]).exit_code(), 0);
    assert!(fixture.calls().ends_with("switch\n--flake\ngithub:o/r/2222222222222222222222222222222222222222#host\n--rollback\n"));
}

#[test]
fn a_record_or_held_lock_stops_the_check_before_github() {
    let fixture = Fixture::new("exit 0");
    fixture.github(LIVE, NEW);
    let _holder = fixture.hold_lock();
    fixture.refused(FLAKE, 75);
    assert!(!fixture.0.join("nix-calls").exists(), "resolved outside the lock");
}

#[test]
fn refuses_standalone_activate_even_with_an_expectation() {
    let fixture = Fixture::new("exit 0");
    fixture.refused(&["--expect-live", "generation", "activate"], 64);
    assert!(!fixture.0.join("lock").exists(), "refused before the lock");
}

#[test]
fn refuses_changed_missing_or_dangling_live_system() {
    let fixture = Fixture::new("exit 0");
    fixture.refused(&["--expect-live", "old", "switch"], 75);
    fixture.refused(&["--expect-live", "generation/", "switch"], 75);
    fs::remove_dir(fixture.0.join("generation")).unwrap();
    fixture.refused(SWITCH, 75);
    fs::remove_file(fixture.0.join("live")).unwrap();
    fixture.refused(SWITCH, 75);
}

#[test]
fn refuses_independently_held_lock() {
    let fixture = Fixture::new("exit 0");
    let _holder = fixture.hold_lock();
    fixture.refused(SWITCH, 75);
}

#[test]
fn refuses_symlink_and_nonregular_lock() {
    let fixture = Fixture::new("exit 0");
    let lock = fixture.0.join("lock");
    File::create(fixture.0.join("other")).unwrap();
    symlink("other", &lock).unwrap();
    fixture.refused(SWITCH, 1);
    fs::remove_file(&lock).unwrap();
    fs::create_dir(lock).unwrap();
    fixture.refused(SWITCH, 1);
}

#[test]
fn build_bypasses_held_lock_and_strips_optional_expectation() {
    let fixture = Fixture::new("exit 0");
    let _holder = fixture.hold_lock();
    assert_eq!(fixture.start(&["build"]).exit_code(), 0);
    assert_eq!(
        fixture
            .start(&["--expect-live", "old", "build"])
            .exit_code(),
        0
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("calls")).unwrap(),
        "build\nbuild\n"
    );
}

#[test]
fn forwards_arguments_status_and_releases_lock() {
    let fixture = Fixture::new("exit 42");
    let args = [
        "--expect-live",
        "generation",
        "switch",
        "--flake",
        "path:some dir#host",
    ];
    assert_eq!(fixture.start(&args).exit_code(), 42);
    fixture.assert_unlocked();
    assert_eq!(
        fs::read_to_string(fixture.0.join("lock")).unwrap(),
        "",
        "a finished activation leaves no record"
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("calls")).unwrap(),
        "switch\n--flake\npath:some dir#host\n"
    );
    assert_eq!(
        fs::metadata(fixture.0.join("lock"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o644
    );
}

#[test]
fn background_descendant_does_not_inherit_lock() {
    let fixture = Fixture::new("sleep 4 </dev/null >/dev/null 2>&1 &");
    assert_eq!(fixture.start(SWITCH).exit_code(), 0);
    fixture.assert_unlocked();
}

/// A guard that dies abruptly (SIGKILL, a crash) loses its lock while the
/// activation it started keeps running. Another activation must still be
/// refused until that orphaned activation has exited.
#[test]
fn refuses_while_an_orphaned_activation_outlives_its_guard() {
    // The first call waits for `release`; any later call returns at once.
    let fixture = Fixture::new(
        r#"
        [ ! -e ready ] || exit 0
        : > ready
        n=0
        while [ ! -e release ]; do
            n=$((n + 1))
            [ "$n" -lt 200 ] || exit 1
            sleep 0.1
        done
    "#,
    );
    let first = fixture.start(SWITCH);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !fixture.0.join("ready").exists() {
        assert!(Instant::now() < deadline, "fake did not start");
        thread::sleep(Duration::from_millis(10));
    }
    let pid = libc::pid_t::try_from(first.0.id()).unwrap();
    // Our own unreaped child: SIGKILL cannot be deferred, like a crash.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    let mut first = first;
    first.0.wait().unwrap();

    let refused = fixture.start(SWITCH).exit_code();
    let record = fs::read_to_string(fixture.0.join("lock")).unwrap();
    // Let the orphaned fake end by itself before asserting.
    File::create(fixture.0.join("release")).unwrap();
    assert_eq!(
        refused, 75,
        "a second activation overlapped the orphaned one"
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("calls")).unwrap(),
        "switch\n"
    );

    // Once the orphan has really exited, its stale record blocks nothing.
    let orphan: libc::pid_t = record.split_whitespace().next().unwrap().parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    while running(orphan) {
        assert!(Instant::now() < deadline, "orphaned fake did not exit");
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(fixture.start(SWITCH).exit_code(), 0);
    assert_eq!(
        fs::read_to_string(fixture.0.join("calls")).unwrap(),
        "switch\nswitch\n"
    );
}

/// Whether a process exists, read from the kernel; sends nothing.
fn running(pid: libc::pid_t) -> bool {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    // A zombie is still listed until its new parent reaps it.
    n == size && info.pbi_status != libc::SZOMB
}

/// darwin-rebuild must start with default signal dispositions. Rust ignores
/// SIGPIPE in the guard itself, and an ignored signal survives exec.
#[test]
fn activation_gets_the_default_sigpipe_disposition() {
    // The fake sends SIGPIPE to itself: by default that ends it (128 + 13).
    let fixture = Fixture::new("kill -PIPE $$\nexit 0");
    assert_eq!(fixture.start(SWITCH).exit_code(), 128 + libc::SIGPIPE);
}

#[test]
fn refuses_an_unreadable_activation_record() {
    let fixture = Fixture::new("exit 0");
    fs::write(fixture.0.join("lock"), "not a record\n").unwrap();
    fixture.refused(SWITCH, 75);
}

#[test]
fn holds_lock_through_relayed_signals_until_child_exits() {
    let fixture = Fixture::new(
        r#"
        : > ready
        n=0
        while [ ! -e release ]; do
            n=$((n + 1))
            [ "$n" -lt 200 ] || exit 1
            sleep 0.1
        done
        exit 37
    "#,
    );
    let mut first = fixture.start(SWITCH);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !fixture.0.join("ready").exists() {
        assert!(first.0.try_wait().unwrap().is_none());
        assert!(Instant::now() < deadline, "fake did not start");
        thread::sleep(Duration::from_millis(10));
    }

    let pid = libc::pid_t::try_from(first.0.id()).unwrap();
    for signal in [libc::SIGHUP, libc::SIGTERM] {
        // This is our own unreaped child, so its PID cannot be reused.
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
        assert_eq!(fixture.start(SWITCH).exit_code(), 75);
        assert!(first.0.try_wait().unwrap().is_none());
        assert_eq!(
            fs::read_to_string(fixture.0.join("calls")).unwrap(),
            "switch\n"
        );
    }
    File::create(fixture.0.join("release")).unwrap();
    assert_eq!(first.exit_code(), 37);
    fixture.assert_unlocked();
}
