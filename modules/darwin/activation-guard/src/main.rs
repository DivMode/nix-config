use serde_json::Value;
use std::env;
use std::ffi::{CString, OsStr, OsString};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{self, Command, Stdio};

const USAGE: i32 = 64;
/// The requested commit would undo the live system.
const STALE: i32 = 65;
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

/// Run a command that prints JSON on success.
fn json(command: &mut Command) -> Result<Value, String> {
    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("{:?}: {error}", command.get_program()))?;
    if !output.status.success() {
        return Err(format!("{:?} failed ({})", command.get_program(), output.status));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("{:?} printed no JSON: {error}", command.get_program()))
}

fn is_commit(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// A flake reference resolved to one commit of a GitHub repository.
struct Pinned {
    owner: String,
    repo: String,
    rev: String,
}

impl Pinned {
    /// Resolve the reference now, past Nix's cache of branch heads
    /// (tarball-ttl), so `main` means GitHub's main at this moment.
    fn resolve(nix: &OsStr, reference: &str) -> Result<Option<Self>, String> {
        let mut command = Command::new(nix);
        command.args([
            "--extra-experimental-features",
            "nix-command flakes",
            "flake",
            "metadata",
            "--json",
            "--refresh",
            reference,
        ]);
        // Through the daemon, as darwin-rebuild itself does, never root's
        // direct access to the store database.
        if env::var_os("NIX_REMOTE").is_none() {
            command.env("NIX_REMOTE", "daemon");
        }
        let metadata = json(&mut command)?;
        let locked = &metadata["locked"];
        let field = |name: &str| locked[name].as_str().map(str::to_owned);
        Ok(match (field("type").as_deref(), field("owner"), field("repo"), field("rev")) {
            (Some("github"), Some(owner), Some(repo), Some(rev)) if is_commit(&rev) => {
                Some(Self { owner, repo, rev })
            }
            _ => None,
        })
    }

    fn api(&self, curl: &OsStr, path: &str) -> Result<Value, String> {
        json(Command::new(curl).args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "30",
            "--header",
            "Accept: application/vnd.github+json",
            &format!("https://api.github.com/repos/{}/{}/{path}", self.owner, self.repo),
        ]))
    }

    /// Whether `base` is this commit or one of its ancestors.
    fn contains(&self, curl: &OsStr, base: &str) -> Result<bool, String> {
        if base == self.rev {
            return Ok(true);
        }
        let compare = self.api(curl, &format!("compare/{base}...{}", self.rev))?;
        Ok(matches!(compare["status"].as_str(), Some("ahead" | "identical")))
    }

    /// Whether this commit carries the live commit's change: it contains the
    /// commit itself, or the squash merge that landed it on main (a branch
    /// activated before its PR merged, as nixup does).
    fn carries(&self, curl: &OsStr, live: &str) -> Result<bool, String> {
        if self.contains(curl, live)? {
            return Ok(true);
        }
        let pulls = self.api(curl, &format!("commits/{live}/pulls"))?;
        for pull in pulls.as_array().into_iter().flatten() {
            let merged = !pull["merged_at"].is_null() && pull["base"]["ref"] == "main";
            if let Some(merge) = pull["merge_commit_sha"].as_str().filter(|_| merged) {
                if is_commit(merge) && self.contains(curl, merge)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// The commit the live system was built from, if it recorded one.
fn live_revision(link: &Path) -> Result<Option<String>, String> {
    let file = link.join("darwin-version.json");
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", file.display())),
    };
    let version: Value =
        serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(version["configurationRevision"].as_str().map(str::to_owned))
}

/// Refuse to replace the live system with a commit that does not contain it.
/// On 2026-12-03 one session activated an unmerged branch and, two minutes
/// later, another activated a different one, silently undoing it.
fn check_live(curl: &OsStr, link: &Path, pinned: &Pinned) -> Result<Option<i32>, String> {
    let Some(live) = live_revision(link)? else {
        eprintln!("warning: the live system records no revision; allowing activation");
        return Ok(None);
    };
    if !is_commit(&live) {
        eprintln!("error: the live system was built from {live}, which no GitHub commit can contain. Pass --replace-live to replace it deliberately.");
        return Ok(Some(STALE));
    }
    if pinned.carries(curl, &live)? {
        return Ok(None);
    }
    eprintln!(
        "error: {}/{} {} does not contain the live commit {live}. Merge or rebase onto it, or pass --replace-live for a deliberate rollback.",
        pinned.owner, pinned.repo, pinned.rev
    );
    Ok(Some(STALE))
}

fn run() -> io::Result<i32> {
    let argv: Vec<_> = env::args_os().collect();
    let [_, lock_path, link, nix, curl, real, args @ ..] = &argv[..] else {
        eprintln!("usage: nix-config-activation-guard <lock-file> <current-system-link> <nix> <curl> <real-darwin-rebuild> [args...]");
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
    // The guard's own flag, wherever it is typed; darwin-rebuild never sees it.
    let replace_live = args.iter().any(|arg| arg == "--replace-live");
    let mut args: Vec<OsString> = args
        .iter()
        .filter(|arg| *arg != "--replace-live")
        .cloned()
        .collect();
    // Standalone `activate` finds its system by stripping /sw/bin/darwin-rebuild
    // from $0 (pinned nix-darwin's darwin-rebuild, line 213). Run from its store
    // path here, $0 has no such suffix, so it would activate nothing sensible.
    // Nothing in this repository uses it; refuse it rather than misrun it.
    if args.iter().any(|arg| arg == "activate") {
        eprintln!("error: `darwin-rebuild activate` is not supported through the activation guard; use darwin-rebuild switch --flake");
        return Ok(USAGE);
    }
    if !activating {
        return Err(Command::new(real).args(&args).exec());
    }
    // Without --expect-live (which scripts/rebuild.sh passes after its own
    // checks), the guard resolves and checks the commit itself. A generation
    // rollback names no commit to check, so it must be asked for explicitly.
    // darwin-rebuild takes the LAST action and the LAST --flake it is given,
    // so the guard checks the only one or refuses: a rollback anywhere in the
    // arguments, or a second --flake, would replace what was checked.
    let rolling_back = args.iter().any(|arg| {
        matches!(arg.as_bytes(), b"--rollback" | b"--switch-generation" | b"-G")
    });
    let switching = !rolling_back && args.iter().any(|arg| arg == "switch");
    let flakes: Vec<usize> = (0..args.len()).filter(|&i| args[i] == "--flake").collect();
    let flake = flakes.first().map(|index| index + 1);
    if expected.is_none() && !replace_live {
        if !switching {
            eprintln!("error: a generation rollback replaces the live system without checking it; pass --replace-live to do it deliberately");
            return Ok(USAGE);
        }
        let reference = flake.and_then(|index| args.get(index));
        if flakes.len() != 1 || reference.is_none_or(|arg| arg.as_bytes().starts_with(b"-")) {
            eprintln!("error: activate with exactly one darwin-rebuild switch --flake github:OWNER/REPO#HOST");
            return Ok(USAGE);
        }
    }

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
        Ok(_) if expected.is_none() => None,
        Ok(target) if Some(target.as_os_str()) == expected.map(|path| path.as_os_str()) => None,
        Ok(target) => Some(target.display().to_string()),
        Err(error) => Some(format!("<unreadable: {error}>")),
    };
    if let Some(actual) = actual {
        eprintln!(
            "error: expected {} to point to {}, actual {actual}; rebuild again",
            link.display(),
            expected.map_or(Path::new("a live system"), Path::new).display()
        );
        return Ok(RETRY);
    }

    // Resolve and check under the lock, so no other activation can change
    // the live system between this check and darwin-rebuild, and pin the
    // commit, so darwin-rebuild builds exactly the commit that was checked.
    if let (None, true, Some(index)) = (expected, switching, flake) {
        let Some(reference) = args.get(index).and_then(|arg| arg.to_str()) else {
            eprintln!("error: --flake requires a reference");
            return Ok(USAGE);
        };
        let (base, attribute) = match reference.rsplit_once('#') {
            Some((base, attribute)) => (base, Some(attribute)),
            None => (reference, None),
        };
        let pinned = match Pinned::resolve(nix, base) {
            Ok(pinned) => pinned,
            Err(error) => {
                eprintln!("error: could not resolve {base}: {error}");
                return Ok(RETRY);
            }
        };
        match pinned {
            Some(pinned) => {
                if replace_live {
                    eprintln!("warning: replacing the live system without checking that {} contains it", pinned.rev);
                } else {
                    match check_live(curl, link, &pinned) {
                        Ok(None) => {}
                        Ok(Some(code)) => return Ok(code),
                        Err(error) => {
                            eprintln!("error: could not check the live system against {}: {error}", pinned.rev);
                            return Ok(RETRY);
                        }
                    }
                }
                let attribute = attribute.map(|attribute| format!("#{attribute}")).unwrap_or_default();
                args[index] = format!("github:{}/{}/{}{attribute}", pinned.owner, pinned.repo, pinned.rev).into();
            }
            None if replace_live => {
                eprintln!("warning: activating {reference}, which names no GitHub commit, without checking the live system");
            }
            None => {
                eprintln!("error: {reference} does not resolve to a GitHub commit, so it cannot be checked against the live system. Activate a pushed commit (github:OWNER/REPO), or pass --replace-live.");
                return Ok(USAGE);
            }
        }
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

    run_recorded(&lock, real.as_bytes(), &args)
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
