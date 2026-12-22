//! A release handed over a Unix socket (../release-socket.nix).
//!
//! launchd owns the socket and hands it to `listen`, which stays running and
//! starts `serve` for each connection. The client (`request`) sends one commit
//! SHA and receives the release's output and its exit status.
//!
//! Wire format. Client to server: one line, 40 lowercase hex digits and
//! `\n`; the client then keeps the connection open until the server closes
//! it, because the server reads end of file as "the client went away" and
//! stops the release. Server to client: frames of one kind byte, a 4-byte
//! big-endian payload length and the payload. Kind `o` carries output; kind
//! `x` carries the exit status in ASCII decimal and is always the last
//! frame. Framing keeps output from ever passing as the exit status, and a
//! connection that ends without an `x` frame is a failure.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const OUTPUT: u8 = b'o';
pub const EXIT: u8 = b'x';

/// sysexits.h: the request was not a SHA.
pub const EX_USAGE: i32 = 64;
/// sysexits.h: the socket could not be reached.
pub const EX_UNAVAILABLE: i32 = 69;
/// sysexits.h: another release holds the lock; this one is refused, not queued.
pub const EX_TEMPFAIL: i32 = 75;

const REQUEST_LIMIT: usize = 64;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// The largest frame a client accepts. The server sends at most CHUNK bytes.
const FRAME_LIMIT: usize = 1 << 20;
const CHUNK: usize = 64 * 1024;
/// How long output is still forwarded after the command exits, in case
/// something it started still holds the pipe open.
const DRAIN_AFTER_EXIT: Duration = Duration::from_secs(10);

pub fn valid_sha(sha: &[u8]) -> bool {
    sha.len() == 40
        && sha
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn write_frame(writer: &mut impl Write, kind: u8, payload: &[u8]) -> io::Result<()> {
    let length = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    let mut frame = Vec::with_capacity(5 + payload.len());
    frame.push(kind);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(payload);
    writer.write_all(&frame)?;
    writer.flush()
}

/// Ok(None) is a clean end of file between frames; a frame cut short is an error.
pub fn read_frame(reader: &mut impl Read) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut header = [0u8; 5];
    let mut filled = 0;
    while filled < header.len() {
        match reader.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let length = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;
    if length > FRAME_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload)?;
    Ok(Some((header[0], payload)))
}

/// The client: send `sha`, copy the output to `output`, and return the
/// release's exit status.
pub fn request(socket: &Path, sha: &str, output: &mut impl Write) -> i32 {
    if !valid_sha(sha.as_bytes()) {
        eprintln!("release-socket: expected a full 40-character lowercase commit SHA, got {sha:?}");
        return EX_USAGE;
    }
    let mut connection = match UnixStream::connect(socket) {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!(
                "release-socket: cannot reach the release service at {}: {error}",
                socket.display()
            );
            return EX_UNAVAILABLE;
        }
    };
    if let Err(error) = connection.write_all(format!("{sha}\n").as_bytes()) {
        eprintln!("release-socket: cannot send the request: {error}");
        return 1;
    }
    loop {
        match read_frame(&mut connection) {
            Ok(Some((OUTPUT, payload))) => {
                if output
                    .write_all(&payload)
                    .and_then(|()| output.flush())
                    .is_err()
                {
                    return 1;
                }
            }
            Ok(Some((EXIT, payload))) => {
                return std::str::from_utf8(&payload)
                    .ok()
                    .and_then(|text| text.parse::<i32>().ok())
                    .filter(|code| (0..=255).contains(code))
                    .unwrap_or(1);
            }
            Ok(Some((kind, _))) => {
                eprintln!("release-socket: unexpected frame kind {kind:#04x}");
                return 1;
            }
            Ok(None) => {
                eprintln!(
                    "release-socket: the service closed the connection without an exit status"
                );
                return 1;
            }
            Err(error) => {
                eprintln!("release-socket: reading from the service failed: {error}");
                return 1;
            }
        }
    }
}

/// Starts `command` for each connection, with the connection as its standard
/// input, until SIGTERM. Then it takes no more connections and returns once
/// every command has ended, so replacing the service never cuts a release off.
///
/// macOS asks its privacy service about the external volume once for each
/// process launchd starts, and what that process starts reuses the answer.
/// Those questions queue behind any permission dialog on screen: on 2026-12-22
/// a test browser's dialog held a release for five minutes. Reading `directory`
/// here asks when the service starts, not when a release does.
pub fn listen(directory: PathBuf, listener: UnixListener, command: Vec<OsString>) -> i32 {
    let Some((program, args)) = command.split_first() else {
        return EX_USAGE;
    };
    let (program, args) = (program.clone(), args.to_vec());
    // Blocked before the first thread starts, so only sigwait receives it.
    // The standard library gives each child an empty signal mask.
    let mut stop: libc::sigset_t = unsafe { std::mem::zeroed() };
    unsafe {
        libc::sigemptyset(&mut stop);
        libc::sigaddset(&mut stop, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &stop, std::ptr::null_mut());
    }
    // Each running command holds a sender, so `finished` disconnects after
    // the last one ends.
    let (running, finished) = mpsc::channel::<()>();
    let accepting = Arc::new(Mutex::new(Some(running)));
    let open = Arc::clone(&accepting);
    thread::spawn(move || {
        if let Err(error) = fs::read_dir(&directory) {
            eprintln!(
                "release-socket: cannot read {}: {error}",
                directory.display()
            );
        }
        loop {
            let connection = match listener.accept() {
                Ok((connection, _)) => connection,
                Err(error) => {
                    eprintln!("release-socket: cannot accept a connection: {error}");
                    thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            let Some(running) = open
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .clone()
            else {
                return;
            };
            let mut command = Command::new(&program);
            command
                .args(&args)
                .stdin(OwnedFd::from(connection))
                .stdout(Stdio::null());
            thread::spawn(move || {
                if let Err(error) = command.status() {
                    eprintln!("release-socket: cannot start the service: {error}");
                }
                drop(running);
            });
        }
    });
    let mut signal = 0;
    while unsafe { libc::sigwait(&stop, &mut signal) } != 0 {}
    drop(
        accepting
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take(),
    );
    let _ = finished.recv();
    0
}

#[derive(Clone)]
pub struct ServeConfig {
    pub repository: PathBuf,
    pub worktree: PathBuf,
    pub branch: String,
    pub lock: PathBuf,
    pub log: PathBuf,
    pub command: Vec<OsString>,
}

/// Writes to the client while it is there, and always to the log.
struct Session {
    client: Option<UnixStream>,
    log: Option<File>,
}

impl Session {
    fn output(&mut self, bytes: &[u8]) {
        if let Some(log) = self.log.as_mut() {
            let _ = log.write_all(bytes);
        }
        if let Some(client) = self.client.as_mut() {
            if write_frame(client, OUTPUT, bytes).is_err() {
                self.client = None;
            }
        }
    }

    fn say(&mut self, message: &str) {
        self.output(format!("release-socket: {message}\n").as_bytes());
    }

    fn log_line(&mut self, message: &str) {
        if let Some(log) = self.log.as_mut() {
            let _ = writeln!(log, "{} release-socket: {message}", utc_now());
        }
    }

    fn finish(mut self, code: i32) -> i32 {
        self.log_line(&format!("exit {code}"));
        if let Some(client) = self.client.as_mut() {
            let _ = write_frame(client, EXIT, code.to_string().as_bytes());
        }
        code
    }
}

/// One connection, from `listen` or a test. Returns the exit status, which
/// was also sent to the client.
pub fn serve(config: &ServeConfig, connection: UnixStream) -> i32 {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&config.log)
        .ok();
    let mut session = Session {
        client: connection.try_clone().ok(),
        log,
    };
    session.log_line("connection");
    let sha = match read_request(&connection) {
        Ok(sha) => sha,
        Err(message) => {
            session.say(&message);
            return session.finish(EX_USAGE);
        }
    };
    session.log_line(&format!("request {sha}"));

    // Held until this process exits. The command does not inherit it: if this
    // process dies, the release under it keeps its own scope locks.
    let lock = match OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&config.lock)
    {
        Ok(lock) => lock,
        Err(error) => {
            session.say(&format!("cannot open {}: {error}", config.lock.display()));
            return session.finish(1);
        }
    };
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            session.say("another release is running; this request is refused, not queued");
            return session.finish(EX_TEMPFAIL);
        }
        Err(TryLockError::Error(error)) => {
            session.say(&format!("cannot lock {}: {error}", config.lock.display()));
            return session.finish(1);
        }
    }

    if let Err(message) = prepare(config, &sha) {
        session.say(&message);
        return session.finish(1);
    }
    if session.client.is_none() || client_gone(&connection) {
        session.log_line("client went away before the release started; not starting it");
        return session.finish(1);
    }
    session.say(&format!(
        "{} is at {sha}; running the release",
        config.worktree.display()
    ));
    let code = run(config, &sha, connection, &mut session);
    drop(lock);
    session.finish(code)
}

/// True once the client has closed its end or the connection failed. Never
/// blocks and consumes nothing.
fn client_gone(connection: &UnixStream) -> bool {
    let mut byte = 0u8;
    let read = unsafe {
        libc::recv(
            connection.as_raw_fd(),
            (&mut byte as *mut u8).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    read == 0 || (read < 0 && io::Error::last_os_error().kind() != io::ErrorKind::WouldBlock)
}

fn read_request(connection: &UnixStream) -> Result<String, String> {
    let mut reader = connection;
    reader
        .set_read_timeout(Some(REQUEST_TIMEOUT))
        .map_err(|error| format!("cannot set the request timeout: {error}"))?;
    let mut request = Vec::new();
    let mut buffer = [0u8; REQUEST_LIMIT + 1];
    while !request.contains(&b'\n') && request.len() <= REQUEST_LIMIT {
        match reader.read(&mut buffer[..REQUEST_LIMIT + 1 - request.len()]) {
            Ok(0) => break,
            Ok(read) => request.extend_from_slice(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(format!("no request received: {error}")),
        }
    }
    reader
        .set_read_timeout(None)
        .map_err(|error| format!("cannot clear the request timeout: {error}"))?;
    match request.split_last() {
        Some((b'\n', sha)) if valid_sha(sha) => Ok(String::from_utf8_lossy(sha).into_owned()),
        _ => Err("expected one line holding a full 40-character lowercase commit SHA".to_owned()),
    }
}

fn git(directory: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("git {}: {error}", args.join(" ")))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(format!(
            "git -C {} {} failed ({}): {}",
            directory.display(),
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Checks the SHA is on the branch, then moves the dedicated worktree to it.
/// Nothing from the SHA's tree runs before this succeeds: the canonical
/// checkout also holds commits from unmerged branches.
fn prepare(config: &ServeConfig, sha: &str) -> Result<(), String> {
    let repository = &config.repository;
    let worktree = &config.worktree;
    let root = git(repository, &["rev-parse", "--show-toplevel"])?;
    if Path::new(&root) != repository {
        return Err(format!("{} is not a Git root", repository.display()));
    }
    let common = git(
        repository,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    // Without --refmap= Git also applies remote.origin.fetch, so even an
    // explicit destination can race an ordinary fetch updating origin/<branch>.
    // Two services of one repository can fetch at the same moment, and Git
    // refuses the second lock on a shared ref, so each has its own.
    let service = worktree
        .file_name()
        .ok_or_else(|| format!("{} has no name", worktree.display()))?
        .to_string_lossy();
    let target = format!("refs/release-socket/{service}/{}", config.branch);
    git(
        repository,
        &[
            "fetch",
            "--quiet",
            "--refmap=",
            "--no-write-fetch-head",
            "--no-tags",
            "origin",
            &format!("+refs/heads/{}:{target}", config.branch),
        ],
    )?;
    git(
        repository,
        &["cat-file", "-e", &format!("{sha}^{{commit}}")],
    )
    .map_err(|_| format!("{sha} is not a commit in {}", repository.display()))?;
    let ancestry = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(["merge-base", "--is-ancestor", sha, &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("git merge-base: {error}"))?;
    match ancestry.code() {
        Some(0) => {}
        Some(1) => return Err(format!("{sha} is not on origin/{}; refused", config.branch)),
        _ => {
            return Err(format!(
                "cannot check whether {sha} is on origin/{}",
                config.branch
            ))
        }
    }

    if !worktree.exists() {
        git(
            repository,
            &[
                "worktree",
                "add",
                "--quiet",
                "--detach",
                &worktree.to_string_lossy(),
                sha,
            ],
        )?;
    }
    // The worktree belongs to this service: anything unexpected fails the
    // release instead of being overwritten.
    let root = git(worktree, &["rev-parse", "--show-toplevel"])?;
    if Path::new(&root) != worktree {
        return Err(format!("{} is not a Git root", worktree.display()));
    }
    let worktree_common = git(
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    if worktree_common != common {
        return Err(format!(
            "{} is not a worktree of {}",
            worktree.display(),
            repository.display()
        ));
    }
    let changes = git(
        worktree,
        &["status", "--porcelain", "--untracked-files=all"],
    )?;
    if !changes.is_empty() {
        return Err(format!(
            "{} has local changes:\n{changes}",
            worktree.display()
        ));
    }
    // Ignored files are not in that status; never let a newly tracked path
    // replace one.
    git(
        worktree,
        &[
            "checkout",
            "--quiet",
            "--no-overwrite-ignore",
            "--detach",
            sha,
        ],
    )?;
    let head = git(worktree, &["rev-parse", "HEAD"])?;
    if head != sha {
        return Err(format!("{} is at {head}, not {sha}", worktree.display()));
    }
    // The status above was empty, so a file untracked now is one an earlier
    // release generated under an ignore rule this commit dropped. Left there,
    // it would fail the next release. The second --force covers the clones a
    // package manager keeps in such a directory.
    git(worktree, &["clean", "--quiet", "-d", "--force", "--force"])?;
    Ok(())
}

enum Event {
    Output(Vec<u8>),
    OutputClosed,
    Exited,
    ClientGone,
}

/// Runs the command with the SHA appended and forwards its output. When the
/// client goes away first, the command gets one SIGTERM, which the release
/// handles as an interruption.
fn run(config: &ServeConfig, sha: &str, connection: UnixStream, session: &mut Session) -> i32 {
    let Some((program, args)) = config.command.split_first() else {
        session.say("no command configured");
        return 1;
    };
    let (mut reader, writer) = match io::pipe() {
        Ok(pipe) => pipe,
        Err(error) => {
            session.say(&format!("cannot create the output pipe: {error}"));
            return 1;
        }
    };
    let spawned = {
        // The Command owns the pipe's write ends until it is dropped, and the
        // reader sees end of file only once every write end is closed.
        let mut command = Command::new(program);
        command
            .args(args)
            .arg(sha)
            .current_dir(&config.worktree)
            .stdin(Stdio::null());
        match writer.try_clone() {
            Ok(stderr) => {
                command.stdout(writer).stderr(stderr);
                command.spawn()
            }
            Err(error) => Err(error),
        }
    };
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            session.say(&format!(
                "cannot start {}: {error}",
                program.to_string_lossy()
            ));
            return 1;
        }
    };
    let pid = child.id() as libc::pid_t;
    // True until the child has exited. The child is reaped only after this
    // turns false, so its pid cannot be reused while the watcher may signal it.
    let running = Arc::new(Mutex::new(true));
    let (events, received) = mpsc::channel();

    let output_events = events.clone();
    thread::spawn(move || {
        let mut buffer = vec![0u8; CHUNK];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if output_events
                        .send(Event::Output(buffer[..read].to_vec()))
                        .is_err()
                    {
                        return;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = output_events.send(Event::OutputClosed);
    });

    let exit_events = events.clone();
    let exit_running = Arc::clone(&running);
    thread::spawn(move || {
        // Wait without reaping (WNOWAIT): the status stays for child.wait().
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        loop {
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOWAIT,
                )
            };
            if result == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
        *exit_running
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = false;
        let _ = exit_events.send(Event::Exited);
    });

    let watcher_running = Arc::clone(&running);
    thread::spawn(move || {
        let mut connection = connection;
        let mut buffer = [0u8; 64];
        // Anything the client sends after its request is ignored; only end
        // of file or an error means it went away.
        loop {
            match connection.read(&mut buffer) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let running = watcher_running
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if *running {
            // Only the positive pid of the child this process started.
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
            drop(running);
            let _ = events.send(Event::ClientGone);
        }
    });

    let mut output_closed = false;
    let mut exited_at: Option<Instant> = None;
    while !(output_closed && exited_at.is_some()) {
        let event = match exited_at {
            None => received.recv().map_err(|_| RecvTimeoutError::Disconnected),
            // Checked before each receive: a receive with no time left still
            // returns output that keeps arriving.
            Some(at) => match DRAIN_AFTER_EXIT.checked_sub(at.elapsed()) {
                Some(left) if !left.is_zero() => received.recv_timeout(left),
                _ => Err(RecvTimeoutError::Timeout),
            },
        };
        match event {
            Ok(Event::Output(bytes)) => session.output(&bytes),
            Ok(Event::OutputClosed) => output_closed = true,
            Ok(Event::Exited) => exited_at = Some(Instant::now()),
            Ok(Event::ClientGone) => {
                session.client = None;
                session.log_line("client went away; sent SIGTERM to the release");
            }
            Err(RecvTimeoutError::Timeout) => {
                session.say("the command exited but its output is still open; not waiting for it");
                break;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    match child.wait() {
        Ok(status) => status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
            .unwrap_or(1),
        Err(error) => {
            session.say(&format!("cannot read the command's exit status: {error}"));
            1
        }
    }
}

fn utc_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Howard Hinnant's days-to-civil algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}
