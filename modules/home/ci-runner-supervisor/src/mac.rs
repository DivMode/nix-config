use crate::{planner::GuestSlot, random_nonce, Result};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, Metadata, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::Duration;

const POLL: Duration = Duration::from_secs(1);
const FAILURE_BACKOFF: Duration = Duration::from_secs(60);
// An encoded JIT config is a few kilobytes.
const JIT_LIMIT: usize = 64 * 1024;
const LAUNCHER_LIMIT: usize = 1024;
const RUNNING: &[u8] = b"running";
// Files the listener reads from its root, which a job can write: an earlier
// runner identity, and the dotenv and PATH files that Nix's runner package
// loads over the inherited environment, including the JIT input itself.
const STALE: [&str; 7] = [
    ".runner",
    ".credentials",
    ".credentials_rsaparams",
    ".runner_migrated",
    ".credentials_migrated",
    ".env",
    ".path",
];

pub struct Slots {
    dir: PathBuf,
    capacity: usize,
    work_root: PathBuf,
    launcher: Option<PathBuf>,
}

impl Slots {
    pub fn new(
        dir: PathBuf,
        capacity: usize,
        work_root: PathBuf,
        launcher: Option<PathBuf>,
    ) -> Self {
        Self {
            dir,
            capacity,
            work_root,
            launcher,
        }
    }

    /// The listener's work folder, as it goes into the JIT config. It must be
    /// the physical path: actions/checkout hands the job token to Git through
    /// `includeIf.gitdir:<workspace>/.git`, and Git matches that against the
    /// resolved directory, so a symlink anywhere in the path (`/var` is one)
    /// leaves the fetch without credentials (2026-12-04, three jobs failed
    /// with `could not read Username for 'https://github.com'`).
    pub fn work_folder(&self, number: &str) -> String {
        self.work_root
            .join(format!("mac-{number}"))
            .display()
            .to_string()
    }

    fn slot(&self, number: &str) -> Slot {
        Slot {
            dir: self.dir.join(number),
        }
    }

    /// Slots are judged one by one in `status`, so one broken daemon cannot
    /// hold up the others.
    pub fn ready(&self) -> Result<bool> {
        Ok(true)
    }

    /// A slot whose daemon has never published a state, or whose state cannot
    /// be read, counts as running, so nothing is started into it.
    pub fn status(&self) -> Result<BTreeMap<String, GuestSlot>> {
        Ok((1..=self.capacity)
            .map(|number| {
                let number = number.to_string();
                let slot = self.slot(&number);
                let running =
                    slot.available().and_then(
                        |available| {
                            if available {
                                slot.running()
                            } else {
                                Ok(true)
                            }
                        },
                    );
                let stale = matches!(&running, Ok(true))
                    && self.launcher.as_deref().is_some_and(|stable| {
                        slot.launcher_is_stale(stable).unwrap_or_else(|error| {
                            eprintln!(
                                "{}: {error}; ignoring launcher record",
                                slot.dir.join("launcher").display()
                            );
                            false
                        })
                    });
                let running = running.unwrap_or_else(|error| {
                    eprintln!("{}; leaving the slot alone", slot.error(error));
                    true
                });
                (
                    number,
                    GuestSlot {
                        running,
                        present: running,
                        stale,
                    },
                )
            })
            .collect())
    }

    pub fn start(&self, number: &str, encoded: &str) -> Result<()> {
        let slot = self.slot(number);
        if slot.running().map_err(|error| slot.error(error))? {
            return Err(format!("slot {number} is already running"));
        }
        write_atomic(&slot.dir.join("jit"), encoded.as_bytes()).map_err(|error| slot.error(error))
    }

    pub fn stop(&self, number: &str) -> Result<()> {
        let slot = self.slot(number);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(slot.dir.join("stop"))
        {
            Ok(_) => Ok(()),
            // No slot directory means no daemon to stop.
            Err(error)
                if matches!(error.kind(), ErrorKind::AlreadyExists | ErrorKind::NotFound) =>
            {
                Ok(())
            }
            Err(error) => Err(slot.error(error)),
        }
    }
}

fn metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reads at most `limit` bytes of a regular file, or None when it is absent.
/// The slot directory is writable by jobs, so a symlink or FIFO planted there
/// must not be followed or block the reader (InvalidData instead). The flag
/// values are from sys/fcntl.h.
fn read_regular(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "macos")]
    options.custom_flags(0x0100 | 0x0004); // O_NOFOLLOW | O_NONBLOCK
    #[cfg(target_os = "linux")]
    options.custom_flags(0o400000 | 0o4000);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        // O_NOFOLLOW refuses a symlink with ELOOP.
        Err(error) if error.raw_os_error() == Some(62) || error.raw_os_error() == Some(40) => {
            return Err(io::Error::new(ErrorKind::InvalidData, "is a symlink"));
        }
        Err(error) => return Err(error),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "is not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

fn unlink(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    let nonce = random_nonce()?;
    let temp = path.with_extension(format!("tmp-{nonce:08x}"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let result = file
        .write_all(content)
        .and_then(|()| file.set_permissions(Permissions::from_mode(0o640)))
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = unlink(&temp);
    }
    result
}

struct Slot {
    dir: PathBuf,
}

impl Slot {
    fn error(&self, error: io::Error) -> String {
        format!("{}: {error}", self.dir.display())
    }

    /// Whether the slot's daemon has started and published a state.
    fn available(&self) -> io::Result<bool> {
        Ok(metadata(&self.dir.join("state"))?.is_some())
    }

    fn running(&self) -> io::Result<bool> {
        // Check jit first: the slot publishes running before unlinking it.
        Ok(self.jit_pending()? || self.state()?.is_some_and(|bytes| bytes == RUNNING))
    }

    fn jit_pending(&self) -> io::Result<bool> {
        Ok(metadata(&self.dir.join("jit"))?.is_some_and(|jit| jit.is_file()))
    }

    fn state(&self) -> io::Result<Option<Vec<u8>>> {
        read_regular(&self.dir.join("state"), RUNNING.len() + 1)
    }

    fn launcher_is_stale(&self, stable: &Path) -> io::Result<bool> {
        // A queued JIT can belong to the next daemon. Its predecessor's
        // launcher record applies only while the listener state is running.
        if self.jit_pending()? || !self.state()?.is_some_and(|state| state == RUNNING) {
            return Ok(false);
        }
        let Some(bytes) = read_regular(&self.dir.join("launcher"), LAUNCHER_LIMIT)? else {
            return Ok(false);
        };
        // The slot directory is job-writable, but jobs run as the slot's own
        // account: a planted record can only retire this slot's idle
        // registration early or keep it on its generation until its next job.
        let current = stable.canonicalize()?;
        Ok(bytes != current.as_os_str().as_encoded_bytes())
    }

    fn idle(&self) -> io::Result<()> {
        unlink(&self.dir.join("stop"))?;
        write_atomic(&self.dir.join("state"), b"idle")
    }

    fn take_jit(&self, runner_root: &Path) -> io::Result<Option<String>> {
        let jit = self.dir.join("jit");
        let encoded = match read_regular(&jit, JIT_LIMIT) {
            Ok(Some(bytes)) => String::from_utf8(bytes).map_err(io::Error::other)?,
            Ok(None) => return Ok(None),
            // Not a config the supervisor wrote (a job can write here): drop it.
            Err(error) if error.kind() == ErrorKind::InvalidData => {
                eprintln!("{}: {error}; removing it", jit.display());
                unlink(&jit)?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        write_atomic(&self.dir.join("state"), RUNNING)?;
        fs::remove_file(jit)?;
        // The listener tries .runner_migrated before the JIT settings
        // (actions/runner v2.338.2 Runner.cs, "First try using migrated
        // settings"), so a leftover one would revive the old persistent
        // registration in place of this single-job runner.
        for name in STALE {
            unlink(&runner_root.join(name))?;
        }
        Ok(Some(encoded))
    }

    fn stop_requested(&self) -> io::Result<bool> {
        Ok(metadata(&self.dir.join("stop"))?.is_some())
    }

    /// Waits for the listener and returns whether it failed on its own.
    fn wait_for_listener(&self, child: &mut Child) -> io::Result<bool> {
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(!status.success());
            }
            if self.stop_requested()? {
                if let Err(error) = child.kill() {
                    // The listener may have exited between try_wait and kill.
                    if child.try_wait()?.is_none() {
                        return Err(error);
                    }
                }
                child.wait()?;
                return Ok(false);
            }
            sleep(POLL);
        }
    }

    fn run(
        &self,
        runner_root: &Path,
        listener: &Path,
        launcher: Option<(&Path, &Path)>,
    ) -> io::Result<()> {
        // Publish the generation this slot runs, for the supervisor's stale check.
        if let Some((_, store)) = launcher {
            write_atomic(
                &self.dir.join("launcher"),
                store.as_os_str().as_encoded_bytes(),
            )?;
        }
        // Clear stops left by the previous invocation before taking a new JIT
        // config. The supervisor reissues a stop if the registration is gone.
        self.idle()?;
        let encoded = loop {
            // Check the launcher before taking work: a config queued after a
            // switch stays in place for the restarted slot on the new
            // generation. A switch between the two steps leaves a listener on
            // the old one, which the supervisor retires as stale.
            if let Some((stable, store)) = launcher {
                match stable.canonicalize() {
                    Ok(current) if current != store => return Ok(()),
                    Ok(_) => {}
                    Err(error) => eprintln!("{}: {error}", stable.display()),
                }
            }
            if let Some(encoded) = self.take_jit(runner_root)? {
                break encoded;
            }
            sleep(POLL);
        };

        // A stop for a pending config can be handled before a listener
        // takes a job. The supervisor will refill the slot if desired.
        if !self.stop_requested()? {
            let mut child = Command::new(listener)
                .args(["run", "--startuptype", "service"])
                .env("ACTIONS_RUNNER_INPUT_JITCONFIG", encoded)
                .spawn()?;
            match self.wait_for_listener(&mut child) {
                // A listener that cannot start (it exits with an error
                // when it cannot write the JIT identity, Runner.cs) would
                // otherwise look like a finished job, and the supervisor
                // would register a replacement every few seconds.
                Ok(true) => {
                    eprintln!("listener failed; slot idle again in {FAILURE_BACKOFF:?}");
                    sleep(FAILURE_BACKOFF);
                }
                Ok(false) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            }
        }
        // A JIT listener takes one job. KeepAlive restarts the slot using the
        // current generation after the listener exits or a stop is handled.
        self.idle()
    }
}

pub fn run_slot(mut args: impl Iterator<Item = String>) -> Result<()> {
    let (Some(dir), Some(listener), None) = (args.next(), args.next(), args.next()) else {
        return Err("usage: ci-runner-supervisor slot <slot-dir> <listener>".to_owned());
    };
    let runner_root = env::var_os("RUNNER_ROOT").ok_or_else(|| "missing RUNNER_ROOT".to_owned())?;
    // Pin the slot before waiting for a JIT config. Stale identity cleanup
    // must not follow the old absolute path onto a replacement mount.
    env::set_current_dir(&runner_root).map_err(|error| format!("{runner_root:?}: {error}"))?;
    let stable_launcher = env::var_os("RUNNER_SLOT_STABLE_LAUNCHER").map(PathBuf::from);
    let store_launcher = env::var_os("RUNNER_SLOT_STORE_LAUNCHER").map(PathBuf::from);
    let launcher = stable_launcher.as_deref().zip(store_launcher.as_deref());
    // Nix on macOS uses lsof for runtime GC roots (local-gc.cc). Keep the
    // launcher open after exec so the listener keeps its original PATH tools.
    let _launcher_root = launcher
        .map(|(_, store)| {
            fs::File::open(store).map_err(|error| format!("{}: {error}", store.display()))
        })
        .transpose()?;
    let slot = Slot { dir: dir.into() };
    slot.run(Path::new("."), Path::new(&listener), launcher)
        .map_err(|error| slot.error(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::os::unix::fs::symlink;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::thread;
    use std::time::Instant;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = random_nonce().unwrap();
            let path = env::temp_dir().join(format!("ci-runner-supervisor-{nonce:08x}"));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn slots(&self, capacity: usize) -> Slots {
            let slots = Slots::new(self.0.clone(), capacity, self.0.join("work"), None);
            for number in 1..=capacity {
                fs::create_dir(slots.slot(&number.to_string()).dir).unwrap();
            }
            slots
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn status_judges_each_slot_and_leaves_an_unstarted_daemon_alone() {
        let temp = TempDir::new();
        let slots = temp.slots(4);
        let idle = slots.slot("1");
        let pending = slots.slot("2");
        let running = slots.slot("3");
        idle.idle().unwrap();
        pending.idle().unwrap();
        slots.start("2", "pending config").unwrap();
        fs::write(running.dir.join("state"), RUNNING).unwrap();
        // Slot 4's daemon never published a state.

        let status = slots.status().unwrap();
        assert_eq!(status.len(), 4);
        assert!(!status["1"].running && !status["1"].present);
        assert!(status["2"].running && status["2"].present);
        assert!(status["3"].running && status["3"].present);
        assert!(status["4"].running, "nothing may be started into slot 4");
        // Stopping a slot whose directory is gone is a no-op, not an error.
        fs::remove_dir(slots.slot("4").dir).unwrap();
        slots.stop("4").unwrap();
    }

    #[test]
    fn planted_fifo_or_symlink_at_jit_is_dropped_without_blocking() {
        let temp = TempDir::new();
        let slots = temp.slots(1);
        let slot = slots.slot("1");
        let jit = slot.dir.join("jit");
        assert!(Command::new("mkfifo").arg(&jit).status().unwrap().success());
        assert_eq!(slot.take_jit(&temp.0).unwrap(), None);
        assert!(metadata(&jit).unwrap().is_none());

        fs::write(temp.0.join("elsewhere"), "not a config").unwrap();
        symlink(temp.0.join("elsewhere"), &jit).unwrap();
        assert_eq!(slot.take_jit(&temp.0).unwrap(), None);
        assert!(metadata(&jit).unwrap().is_none());
    }

    #[test]
    fn start_does_not_replace_pending_or_running_slot() {
        let temp = TempDir::new();
        let slots = temp.slots(1);
        let slot = slots.slot("1");
        slot.idle().unwrap();
        slots.start("1", "first").unwrap();
        assert!(slots.start("1", "second").is_err());
        assert_eq!(fs::read_to_string(slot.dir.join("jit")).unwrap(), "first");
        assert_eq!(slot.take_jit(&temp.0).unwrap().as_deref(), Some("first"));
        assert!(slots.start("1", "second").is_err());
        assert!(!slot.dir.join("jit").exists());
    }

    #[test]
    fn jit_is_published_complete_by_rename_with_mode_0640() {
        let temp = TempDir::new();
        let slots = temp.slots(1);
        let slot = slots.slot("1");
        slots.start("1", "original").unwrap();
        let jit = slot.dir.join("jit");
        assert_eq!(
            fs::metadata(&jit).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let mut before = File::open(&jit).unwrap();

        // Hold the old inode open to distinguish rename from writing in place.
        write_atomic(&jit, b"replacement").unwrap();
        let mut old_content = String::new();
        before.read_to_string(&mut old_content).unwrap();
        assert_eq!(old_content, "original");
        assert_eq!(fs::read_to_string(jit).unwrap(), "replacement");
        assert_eq!(fs::read_dir(&slot.dir).unwrap().count(), 1);
    }

    #[test]
    fn slot_consumes_jit_and_clears_stop() {
        let temp = TempDir::new();
        let slots = temp.slots(1);
        let slot = slots.slot("1");
        let runner = temp.0.join("runner");
        fs::create_dir(&runner).unwrap();
        for name in STALE {
            fs::write(runner.join(name), "old").unwrap();
        }

        slots.stop("1").unwrap();
        slot.idle().unwrap();
        assert!(!slot.stop_requested().unwrap());
        assert_eq!(fs::read(slot.dir.join("state")).unwrap(), b"idle");
        assert_eq!(slot.take_jit(&runner).unwrap(), None);
        slots.start("1", "config").unwrap();
        assert_eq!(slot.take_jit(&runner).unwrap().as_deref(), Some("config"));
        assert!(!slot.dir.join("jit").exists());
        assert_eq!(fs::read(slot.dir.join("state")).unwrap(), b"running");
        for name in STALE {
            assert!(!runner.join(name).exists(), "{name} survived");
        }
        slots.stop("1").unwrap();
        slots.stop("1").unwrap();
        assert!(slot.stop_requested().unwrap());
        slot.idle().unwrap();
        assert!(!slot.stop_requested().unwrap());
        assert_eq!(fs::read(slot.dir.join("state")).unwrap(), b"idle");
    }

    #[test]
    fn startup_clears_stale_stop_before_claiming_replacement_jit() {
        let temp = TempDir::new();
        let slots = temp.slots(1);
        let slot = slots.slot("1");
        slot.idle().unwrap();
        slots.stop("1").unwrap();
        slots.start("1", "replacement config").unwrap();

        // The spawn of a missing executable proves run reached the listener.
        let runner_root = temp.0.clone();
        let (done, result) = mpsc::channel();
        let worker = thread::spawn(move || {
            let listener = runner_root.join("missing-listener");
            done.send(slot.run(&runner_root, &listener, None)).unwrap();
        });
        let error = result
            .recv_timeout(Duration::from_secs(4))
            .expect("slot did not finish startup")
            .expect_err("slot did not attempt to spawn the replacement listener");
        assert_eq!(error.kind(), ErrorKind::NotFound);
        worker.join().unwrap();
        assert!(!slots.slot("1").stop_requested().unwrap());
        assert_eq!(slots.slot("1").state().unwrap().as_deref(), Some(RUNNING));
        assert!(slots.status().unwrap()["1"].running);
    }

    #[test]
    fn slot_returns_after_one_listener_exits() {
        let temp = TempDir::new();
        let slots = temp.slots(1);
        let slot = slots.slot("1");
        slot.idle().unwrap();
        slots.start("1", "config").unwrap();

        let runner_root = temp.0.clone();
        let (done, result) = mpsc::channel();
        let worker = thread::spawn(move || {
            done.send(slot.run(&runner_root, Path::new("true"), None))
                .unwrap();
        });
        result
            .recv_timeout(Duration::from_secs(4))
            .expect("slot did not return after the listener exited")
            .unwrap();
        worker.join().unwrap();
        assert!(!slots.slot("1").running().unwrap());
    }

    #[test]
    fn idle_slot_returns_when_launcher_changes() {
        let temp = TempDir::new();
        let mut slots = temp.slots(1);
        let slot = slots.slot("1");
        let stable = temp.0.join("current-launcher");
        let original = temp
            .0
            .join("00000000000000000000000000000000-slot-launcher/bin/slot-launcher");
        let replacement = temp
            .0
            .join("11111111111111111111111111111111-slot-launcher/bin/slot-launcher");
        fs::create_dir_all(original.parent().unwrap()).unwrap();
        fs::create_dir_all(replacement.parent().unwrap()).unwrap();
        File::create(&original).unwrap();
        File::create(&replacement).unwrap();
        symlink(&original, &stable).unwrap();
        slots.launcher = Some(stable.clone());

        let runner_root = temp.0.clone();
        let stable_path = stable.clone();
        let store_path = original.canonicalize().unwrap();
        let (done, result) = mpsc::channel();
        let worker = thread::spawn(move || {
            done.send(slot.run(
                &runner_root,
                Path::new("true"),
                Some((&stable_path, &store_path)),
            ))
            .unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(4);
        while !slots.slot("1").available().unwrap() {
            assert!(Instant::now() < deadline, "slot did not publish idle state");
            sleep(Duration::from_millis(10));
        }
        let launcher_record = slots.slot("1").dir.join("launcher");
        assert_eq!(
            fs::read(&launcher_record).unwrap(),
            original
                .canonicalize()
                .unwrap()
                .as_os_str()
                .as_encoded_bytes()
        );
        assert!(!slots.status().unwrap()["1"].stale);
        assert!(matches!(
            result.recv_timeout(POLL * 2),
            Err(RecvTimeoutError::Timeout)
        ));

        fs::remove_file(&stable).unwrap();
        assert!(!slots.status().unwrap()["1"].stale);
        assert!(matches!(
            result.recv_timeout(POLL * 2),
            Err(RecvTimeoutError::Timeout)
        ));

        symlink(replacement, stable).unwrap();
        // Work queued after the switch is left for the restarted slot.
        slots.start("1", "replacement config").unwrap();
        result
            .recv_timeout(Duration::from_secs(4))
            .expect("idle slot did not return after the launcher changed")
            .unwrap();
        worker.join().unwrap();
        let slot = slots.slot("1");
        assert!(slot.jit_pending().unwrap(), "the old slot took new work");
        write_atomic(&slot.dir.join("state"), RUNNING).unwrap();
        assert!(!slots.status().unwrap()["1"].stale);
        // A listener running from the old launcher is stale; so is no other.
        slot.take_jit(&temp.0).unwrap().unwrap();
        assert!(slots.status().unwrap()["1"].stale);
        write_atomic(&slot.dir.join("state"), b"idle").unwrap();
        assert!(!slots.status().unwrap()["1"].stale);
    }
}
