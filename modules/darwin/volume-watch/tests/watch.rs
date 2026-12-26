//! The real program against files on the internal disk. A named pipe stands in
//! for a drive that does not answer: opening one waits, in the same call, until
//! somebody opens its other end.

use std::ffi::CString;
use std::fs::{self, OpenOptions, Permissions};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture {
    root: PathBuf,
    /// Stands in for the file on the drive.
    file: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        // Never on an external drive, wherever TMPDIR points.
        let mut base = std::env::temp_dir();
        if base.starts_with("/Volumes") {
            base = "/private/tmp".into();
        }
        let root = base.join(format!(
            "vw-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(root.join("state")).unwrap();
        // Stands in for osascript, whose last argument here is the title.
        // Like a real dialog, one about trouble stays open.
        let dialog = root.join("dialog");
        fs::write(
            &dialog,
            "#!/bin/sh\nfor title; do :; done\necho \"$$ $title\" >> \"$0.log\"\n\
             case $title in *working*) ;; *) exec sleep 60 ;; esac\n",
        )
        .unwrap();
        fs::set_permissions(&dialog, Permissions::from_mode(0o755)).unwrap();
        Fixture {
            file: root.join("file"),
            root,
        }
    }

    fn command(&self, command: &str) -> Command {
        let mut program = Command::new(env!("CARGO_BIN_EXE_volume-watch"));
        program
            .arg(command)
            .arg("--state")
            .arg(self.root.join("state"));
        program
    }

    fn check(&self, give_up: &str) -> Command {
        let mut run = self.command("run");
        run.arg("--file").arg(&self.file);
        run.arg("--dialog").arg(self.root.join("dialog"));
        run.args(["--hang-after", "0.2", "--alert-after", "0"]);
        run.args(["--give-up", give_up, "--no-preflight"]);
        run.stderr(Stdio::piped());
        run
    }

    fn check_now(&self) -> Output {
        let output = self.check("60").output().unwrap();
        assert!(output.status.success(), "{output:?}");
        output
    }

    fn state(&self) -> String {
        let text = fs::read_to_string(self.root.join("state/status")).unwrap_or_default();
        text.lines()
            .find_map(|line| line.strip_prefix("state="))
            .unwrap_or("none")
            .to_owned()
    }

    /// The exit code and text of `volume-watch status`.
    fn status(&self) -> (i32, String) {
        let output = self.command("status").output().unwrap();
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stdout).unwrap(),
        )
    }

    /// Each dialog shown so far: its process and its title.
    fn dialogs(&self) -> Vec<(i32, String)> {
        fs::read_to_string(self.root.join("dialog.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let (pid, title) = line.split_once(' ').unwrap();
                (pid.parse().unwrap(), title.to_owned())
            })
            .collect()
    }

    fn release(&self) {
        drop(OpenOptions::new().write(true).open(&self.file).unwrap());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Lets go of a reader that a failed test left waiting. Fails at once when
        // there is none.
        for pipe in [self.file.clone(), self.root.join("state/control")] {
            let _ = OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(pipe);
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn pipe(path: &Path) {
    let path = CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(30), "never: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn finish(run: Child) -> String {
    let output = run.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn a_file_that_opens_is_healthy() {
    let fixture = Fixture::new();
    fs::write(&fixture.file, "marker\n").unwrap();
    fixture.check_now();
    let (code, text) = fixture.status();
    assert_eq!((code, fixture.state().as_str()), (0, "healthy"), "{text}");
    assert_eq!(fixture.dialogs(), []);
}

#[test]
fn a_hang_is_reported_while_it_lasts_and_ends_by_itself() {
    let fixture = Fixture::new();
    pipe(&fixture.file);
    let run = fixture.check("60").spawn().unwrap();
    until("reported the hang", || fixture.state() == "stalled");
    until("showed a dialog", || fixture.dialogs().len() == 1);

    // The status does not wait for the drive.
    let asked = Instant::now();
    assert_eq!(fixture.status().0, 1);
    assert!(asked.elapsed() < Duration::from_secs(5));

    // Neither does a second check, which leaves the first one alone.
    let second = fixture.check_now();
    assert!(String::from_utf8_lossy(&second.stderr).contains("not starting another"));

    // Long enough for more reports. They announce nothing new.
    thread::sleep(Duration::from_secs(1));
    assert_eq!(fixture.dialogs().len(), 1);

    fixture.release();
    finish(run);
    assert_eq!(fixture.state(), "healthy");
    until("announced the end", || fixture.dialogs().len() == 2);
    let dialogs = fixture.dialogs();
    assert!(dialogs[0].1.contains("stopped answering"), "{dialogs:?}");
    assert!(dialogs[1].1.contains("working"), "{dialogs:?}");
    until("closed the first dialog", || {
        let gone = unsafe { libc::kill(dialogs[0].0, 0) };
        gone != 0
    });
}

#[test]
fn a_hang_that_goes_on_is_ended_and_checked_again() {
    let fixture = Fixture::new();
    pipe(&fixture.file);
    for _ in 0..2 {
        // Ends only once its reader is gone.
        finish(fixture.check("0.5").spawn().unwrap());
        assert_eq!(fixture.state(), "stalled");
    }
    until("showed a dialog", || !fixture.dialogs().is_empty());

    fs::remove_file(&fixture.file).unwrap();
    fs::write(&fixture.file, "marker\n").unwrap();
    fixture.check_now();
    assert_eq!(fixture.state(), "healthy");
    until("announced the end", || fixture.dialogs().len() == 2);
    let (code, text) = fixture.status();
    assert_eq!(code, 0);
    assert!(text.contains("Last trouble: stalled"), "{text}");
}

#[test]
fn a_reader_that_outlives_its_check_still_counts_until_its_own_deadline() {
    let fixture = Fixture::new();
    pipe(&fixture.file);
    let mut run = fixture.check("3").spawn().unwrap();
    until("reported the hang", || fixture.state() == "stalled");
    run.kill().unwrap();
    run.wait().unwrap();

    let next = fixture.check_now();
    assert!(String::from_utf8_lossy(&next.stderr).contains("not starting another"));
    fs::remove_file(&fixture.file).unwrap();
    fs::write(&fixture.file, "marker\n").unwrap();
    until("the reader ended itself", || {
        fixture.check_now();
        fixture.state() == "healthy"
    });
}

#[test]
fn a_file_that_is_refused_or_gone_is_told_apart() {
    let fixture = Fixture::new();
    fixture.check_now();
    assert_eq!(
        (fixture.status().0, fixture.state().as_str()),
        (1, "missing")
    );
    fs::write(&fixture.file, "marker\n").unwrap();
    fs::set_permissions(&fixture.file, Permissions::from_mode(0)).unwrap();
    fixture.check_now();
    assert_eq!(
        (fixture.status().0, fixture.state().as_str()),
        (1, "denied")
    );
}

#[test]
fn the_drive_is_not_blamed_when_the_internal_disk_hangs_too() {
    let fixture = Fixture::new();
    pipe(&fixture.file);
    pipe(&fixture.root.join("state/control"));
    finish(fixture.check("0.5").spawn().unwrap());
    assert_eq!(fixture.state(), "mac-slow");
}

#[test]
fn an_old_report_is_not_taken_for_the_present() {
    let fixture = Fixture::new();
    assert_eq!(fixture.status().0, 2);
    fs::write(&fixture.file, "marker\n").unwrap();
    fixture.check_now();
    let path = fixture.root.join("state/status");
    let old: String = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| match line.strip_prefix("checked=") {
            Some(time) => format!("checked={}\n", time.parse::<u64>().unwrap() - 600),
            None => format!("{line}\n"),
        })
        .collect();
    fs::write(&path, old).unwrap();
    let (code, text) = fixture.status();
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("watch has stopped"), "{text}");
}
