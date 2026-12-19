use std::env;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{self, Command};

const USAGE: i32 = 64;
const RETRY: i32 = 75;

fn open_lock(path: &Path) -> io::Result<File> {
    // Keep a newly created lock readable by rebuild-lock.sh even under a
    // restrictive umask. This process is single-threaded and has no child yet.
    let mask = unsafe { libc::umask(0o022) };
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o644)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path);
    unsafe { libc::umask(mask) };
    let file = file?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("activation lock must be a regular file"));
    }
    Ok(file)
}

extern "C" fn stay_alive(_: libc::c_int) {}

/// A process's start time: with its pid, it names one process even after
/// the pid is reused.
fn started(pid: libc::pid_t) -> Option<(u64, u64)> {
    // SAFETY: proc_bsdinfo is plain data; zero is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a proc_bsdinfo of exactly the size passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    // An exited process stays listed as a zombie until its parent (launchd,
    // for an orphan) reaps it; it is no longer running.
    (n == size && info.pbi_status != libc::SZOMB)
        .then_some((info.pbi_start_tvsec, info.pbi_start_tvusec))
}

/// The lock file records the running activation as "pid sec usec". The lock
/// dies with this process, but the activation may not (SIGKILL, a crash):
/// the record is what lets the next guard see that it still runs.
fn parse_record(record: &str) -> Option<(libc::pid_t, u64, u64)> {
    let mut fields = record.split_whitespace();
    let parsed = (
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
    );
    fields.next().is_none().then_some(parsed)
}

/// Start darwin-rebuild, record it, and wait for it. The child is held
/// between fork and exec until the record is written: if this process dies
/// first, the child reads end-of-file and exits without running anything,
/// so no activation ever runs unrecorded.
fn run_recorded(lock: &File, real: &[u8], args: &[std::ffi::OsString]) -> io::Result<i32> {
    let program = CString::new(real)?;
    let mut owned = vec![program.clone()];
    for arg in args {
        owned.push(CString::new(arg.as_bytes())?);
    }
    let mut argv: Vec<*const libc::c_char> = owned.iter().map(|a| a.as_ptr()).collect();
    argv.push(std::ptr::null());

    let mut fds = [0; 2];
    // SAFETY: fds has room for the two descriptors pipe writes.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let [hold, release] = fds;
    for fd in fds {
        // SAFETY: fd was just returned by pipe. Neither end survives exec.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // SAFETY: this process is single-threaded; the child makes only
    // async-signal-safe calls (close, read, execv, _exit) before exec.
    let child = unsafe { libc::fork() };
    if child < 0 {
        return Err(io::Error::last_os_error());
    }
    if child == 0 {
        unsafe {
            libc::close(release);
            let mut byte = 0u8;
            loop {
                let n = libc::read(hold, (&mut byte as *mut u8).cast(), 1);
                if n == 1 {
                    break;
                }
                if n < 0 && *libc::__error() == libc::EINTR {
                    continue;
                }
                // The guard died before recording this activation.
                libc::_exit(RETRY);
            }
            // Rust ignores SIGPIPE before main, and an ignored signal survives
            // exec; std's Command resets it, this fork must too.
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
            libc::execv(program.as_ptr(), argv.as_ptr());
            libc::_exit(127);
        }
    }
    // SAFETY: closing this process's copy of the child's end.
    unsafe { libc::close(hold) };
    let recorded = started(child)
        .ok_or_else(|| io::Error::other("cannot read the activation's start time"))
        .and_then(|(sec, usec)| {
            lock.set_len(0)?;
            lock.write_all_at(format!("{child} {sec} {usec}\n").as_bytes(), 0)
        });
    if recorded.is_ok() {
        // SAFETY: release is open; one byte lets the child exec.
        unsafe { libc::write(release, [1u8].as_ptr().cast(), 1) };
    }
    // Unreleased, the child sees end-of-file here and exits.
    // SAFETY: closing this process's own descriptor.
    unsafe { libc::close(release) };

    let mut status = 0;
    loop {
        // SAFETY: waiting for this process's own child.
        if unsafe { libc::waitpid(child, &mut status, 0) } == child {
            break;
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    // The activation has ended: clear its record while the lock is held.
    lock.set_len(0)?;
    recorded?;
    Ok(if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        1
    })
}

fn run() -> io::Result<i32> {
    let argv: Vec<_> = env::args_os().collect();
    let [_, lock_path, link, real, args @ ..] = &argv[..] else {
        eprintln!("usage: nix-config-activation-guard <lock-file> <current-system-link> <real-darwin-rebuild> [args...]");
        return Ok(USAGE);
    };

    let activating = args.iter().any(|arg| {
        matches!(
            arg.as_bytes(),
            b"switch" | b"activate" | b"--rollback" | b"--switch-generation" | b"-G"
        )
    });
    let (expected, args) = match args {
        [flag, path, rest @ ..] if flag == "--expect-live" => (Some(path), rest),
        [flag] if flag == "--expect-live" => {
            eprintln!("error: --expect-live requires a path");
            return Ok(USAGE);
        }
        _ => (None, args),
    };
    // Standalone `activate` finds its system by stripping /sw/bin/darwin-rebuild
    // from $0 (pinned nix-darwin's darwin-rebuild, line 213). Run from its store
    // path here, $0 has no such suffix, so it would activate nothing sensible.
    // Nothing in this repository uses it; refuse it rather than misrun it.
    if args.iter().any(|arg| arg == "activate") {
        eprintln!("error: `darwin-rebuild activate` is not supported through the activation guard; use scripts/rebuild.sh");
        return Ok(USAGE);
    }
    let mut command = Command::new(real);
    command.args(args);
    if !activating {
        return Err(command.exec());
    }
    let Some(expected) = expected else {
        eprintln!("error: your scripts predate the activation guard. Use scripts/rebuild.sh from a current checkout or deliberately pass --expect-live \"$(readlink {})\" first.", Path::new(link).display());
        return Ok(USAGE);
    };

    // Rust opens files close-on-exec. Only this process holds the lock
    // while waiting for darwin-rebuild, never its background descendants.
    let lock_path = Path::new(lock_path);
    let lock = open_lock(lock_path)
        .map_err(|error| io::Error::other(format!("{}: {error}", lock_path.display())))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            eprintln!("error: another nix-config activation is running; rebuild again");
            return Ok(RETRY);
        }
        Err(TryLockError::Error(error)) => return Err(error),
    }

    let mut record = String::new();
    (&lock).read_to_string(&mut record)?;
    if !record.is_empty() {
        match parse_record(&record) {
            None => {
                eprintln!(
                    "error: {} holds an unreadable activation record; refusing",
                    lock_path.display()
                );
                return Ok(RETRY);
            }
            Some((pid, sec, usec)) if started(pid) == Some((sec, usec)) => {
                eprintln!("error: an activation whose guard was interrupted (pid {pid}) is still running; rebuild again after it ends");
                return Ok(RETRY);
            }
            // That activation has ended.
            Some(_) => {}
        }
    }

    let link = Path::new(link);
    let actual = match fs::read_link(link) {
        Ok(target) if !link.exists() => Some(format!("{} (target unavailable)", target.display())),
        Ok(target) if target.as_os_str() == expected => None,
        Ok(target) => Some(target.display().to_string()),
        Err(error) => Some(format!("<unreadable: {error}>")),
    };
    if let Some(actual) = actual {
        eprintln!(
            "error: expected {} to point to {}, actual {actual}; rebuild again",
            link.display(),
            Path::new(expected).display()
        );
        return Ok(RETRY);
    }

    // Caught signals reset to their default disposition on exec. SIG_IGN
    // would also make darwin-rebuild ignore signals relayed by sudo.
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
        // The handler has the C signal ABI and does no work.
        if unsafe { libc::signal(signal, stay_alive as *const () as libc::sighandler_t) }
            == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error());
        }
    }

    run_recorded(&lock, real.as_bytes(), args)
}

fn main() {
    match run() {
        Ok(code) => process::exit(code),
        Err(error) => {
            eprintln!("error: nix-config activation guard: {error}");
            process::exit(1);
        }
    }
}
