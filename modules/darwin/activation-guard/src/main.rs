use std::env;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{self, Command};

const USAGE: i32 = 64;
const RETRY: i32 = 75;

fn open_lock(path: &Path) -> io::Result<File> {
    // Keep a newly created lock readable by rebuild-lock.sh even under a
    // restrictive umask. This process is single-threaded and has no child yet.
    let mask = unsafe { libc::umask(0o022) };
    let file = OpenOptions::new()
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

    let status = command.status()?;
    Ok(status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap()))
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
