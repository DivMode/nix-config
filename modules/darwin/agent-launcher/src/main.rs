use std::env;
use std::fs;
use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{self, Command, ExitStatus};

const FORWARD: [i32; 4] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT];

extern "C" fn child_changed(_: i32) {}

fn run(mut command: Command) -> io::Result<ExitStatus> {
    // Block before spawn so even a very early SIGTERM or SIGCHLD is pending
    // when we enter sigwait. Only this thread ever signals or reaps the child.
    let mut signals = 0;
    let mut original = 0;
    unsafe {
        libc::sigemptyset(&mut signals);
        for signal in FORWARD.into_iter().chain([libc::SIGCHLD]) {
            libc::sigaddset(&mut signals, signal);
        }
        if libc::sigprocmask(libc::SIG_BLOCK, &signals, &mut original) != 0 {
            return Err(io::Error::last_os_error());
        }
        // Darwin discards SIGCHLD with the default disposition, even when
        // blocked: both integration tests left zombies while in __sigwait.
        // exec resets this handler to the default in the child.
        if libc::signal(
            libc::SIGCHLD,
            child_changed as *const () as libc::sighandler_t,
        ) == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error());
        }
        // The child gets launchd's mask and every inheritable descriptor,
        // including the accepted inetd socket on fd 0. Only async-signal-safe
        // operations are allowed between fork and exec.
        command.pre_exec(move || {
            if libc::sigprocmask(libc::SIG_SETMASK, &original, std::ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    let pid = libc::pid_t::try_from(child.id()).expect("positive child pid");
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        let mut signal = 0;
        let error = unsafe { libc::sigwait(&signals, &mut signal) };
        if error == libc::EINTR {
            continue;
        }
        if error != 0 {
            return Err(io::Error::from_raw_os_error(error));
        }
        if FORWARD.contains(&signal) {
            // Even if it has already exited its pid cannot be reused until
            // try_wait reaps it, at which point this loop returns immediately.
            if unsafe { libc::kill(pid, signal) } != 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error);
                }
            }
        }
    }
}

fn main() -> io::Result<()> {
    // A privacy grant covers all children. Accept only the exact invocations
    // in the root-owned manifest installed alongside this executable.
    let file = env::current_exe()?.with_file_name("commands.json");
    let allowed: Vec<Vec<String>> = serde_json::from_slice(&fs::read(file)?)?;
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.is_empty()
        || !allowed
            .iter()
            .any(|job| args.iter().eq(job.iter().map(std::ffi::OsStr::new)))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unknown agent command",
        ));
    }
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]);
    let status = run(command)?;
    if let Some(signal) = status.signal() {
        // launchd distinguishes a signal from a normal exit with 128 + signal.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            let mut set = 0;
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, signal);
            libc::sigprocmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
            libc::raise(signal);
        }
        process::exit(128 + signal);
    }
    process::exit(status.code().unwrap_or(1));
}
