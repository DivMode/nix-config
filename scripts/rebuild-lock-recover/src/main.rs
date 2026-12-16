//! One-shot recovery of the nix-config rebuild lock from an orphaned sudo
//! front-end (#423).
//!
//! rebuild.sh used to hand the rebuild lock's descriptor 9 to
//! `sudo -A … darwin-rebuild switch`. sudo closes it in darwin-rebuild, so the
//! root sudo front-end was the lock's only holder, and one that outlived its
//! command (parent launchd, only child a zombie) held it forever. Nothing may
//! signal that process, so this tool moves the lock *path* to a new inode
//! instead, and only when the evidence proves the old inode protects nothing:
//!
//! 1. Take the recovery lock, so two recoveries cannot interleave.
//! 2. Pin the lock path's inode (O_NOFOLLOW): a regular file of this user with
//!    one link. Probe it: a free lock means there is nothing to recover.
//! 3. Create and lock the successor in the same directory, before touching the
//!    old inode.
//! 4. Evidence, which every later step repeats: the only openers of the old
//!    inode are the named holder's descriptor and this tool's pin (privileged
//!    lsof); the holder is the exact rebuild sudo front-end (binary, argv,
//!    real user, effective root, parent launchd, start time); its only child
//!    is a zombie; and no rebuild.sh, update.sh, nixup or activation process
//!    exists anywhere (privileged ps).
//! 5. Fence: fchmod the pinned inode to 000, so no unprivileged process can
//!    open it any more. Repeat the evidence.
//! 6. Link the old inode to a stale name, then rename the locked successor
//!    over the lock path. rename(2) is atomic: the path always names either
//!    the held old inode or the held successor, never nothing.
//! 7. While still holding the successor, check that the old inode is open
//!    only by the holder (or no longer, if it exited) and the pin, and that
//!    no rebuild or activation process exists other than those holding the
//!    new path (rebuilds waiting on the successor, which serialise normally).
//!    Release only when that is clean; otherwise keep holding and report.
//!
//! A failure or panic before the rename restores the original mode and
//! removes only the names this tool created. After the rename there is no
//! rollback: the swapped state is the safe one. Without --apply it only
//! checks and reports. Output never panics, so a closed terminal or pipe
//! cannot unwind through any of this.
//!
//! Interrupted window: HUP, INT, QUIT and TERM are blocked from step 3 until
//! the release, so only SIGKILL can stop it in between. Killed after the
//! release step began holding, the new lock is released with the process
//! (flock), as for any holder. Killed after the fence,
//! the path keeps the old inode with mode 000, so every rebuild fails loudly
//! (permission denied) instead of waiting; killed after the link, the old
//! inode has a second name. The tool prints the original mode first, and its
//! next run refuses the half-done state (mode, link count, leftover
//! successor) rather than guessing.

macro_rules! say {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

macro_rules! complain {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($t)*);
    }};
}

use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

/// What the process information calls return for one process.
#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub ruid: u32,
    pub euid: u32,
    /// Start time as ps prints it (lstart, C locale).
    pub start: String,
    pub zombie: bool,
    pub exe: String,
    /// The verdict on its argv against the policy's shape. The strings
    /// themselves never leave the check: past argc they are environment.
    pub argv: Result<(), String>,
}

const EXTRA_STRINGS: usize = 32;

/// One row of the process table.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub pid: i32,
    pub ppid: i32,
    pub stat: String,
    pub command: String,
}

/// One process holding a descriptor on a file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Opener {
    pub pid: i32,
    pub fd: String,
}

/// Where the evidence comes from: privileged commands on the live machine,
/// unprivileged ones in tests (whose processes all belong to the test user).
pub trait Evidence {
    fn openers(&self, path: &Path) -> Result<Vec<Opener>, String>;
    fn process(&self, pid: i32, shape: &ArgvShape) -> Result<Proc, String>;
    fn table(&self) -> Result<Vec<Row>, String>;
    /// The path of the executable image the kernel is running for `pid`
    /// (not argv, which a process sets for itself); None when unproven.
    fn executable(&self, pid: i32) -> Option<String>;
}

pub struct System {
    pub privileged: bool,
}

impl System {
    fn command(&self, program: &str) -> Command {
        if self.privileged {
            let mut c = Command::new("/usr/bin/sudo");
            c.arg("-n").arg(program);
            c
        } else {
            Command::new(program)
        }
    }
}

impl Evidence for System {
    fn openers(&self, path: &Path) -> Result<Vec<Opener>, String> {
        let out = self
            .command("/usr/sbin/lsof")
            .args(["-nP", "-F", "pf", "--"])
            .arg(path)
            .output()
            .map_err(|e| format!("lsof: {e}"))?;
        // lsof exits 1, silently, when nothing has the file open.
        let none = out.status.code() == Some(1) && out.stdout.is_empty() && out.stderr.is_empty();
        if !out.status.success() && !none {
            return Err(format!(
                "lsof {} failed ({}): {}",
                path.display(),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        parse_lsof(&String::from_utf8_lossy(&out.stdout))
    }

    fn process(&self, pid: i32, shape: &ArgvShape) -> Result<Proc, String> {
        let (exe, argv) = if self.privileged {
            // KERN_PROCARGS2 refuses a process whose effective uid differs
            // from the caller's. This same binary's --check-holder-argv mode
            // reads it as root, checks the rebuild sudo shape there, and
            // prints only the verdict and the exec path.
            if !matches!(shape, ArgvShape::RebuildSudo) {
                return Err("the privileged argv check knows only the rebuild sudo shape".into());
            }
            let me = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
            let out = Command::new("/usr/bin/sudo")
                .arg("-n")
                .arg(me)
                .args(["--check-holder-argv", &pid.to_string()])
                .output()
                .map_err(|e| format!("sudo --check-holder-argv: {e}"))?;
            let text = String::from_utf8_lossy(&out.stdout);
            let line = text.strip_suffix('\n').unwrap_or(&text);
            match (out.status.code(), line.split_once('\t')) {
                (Some(0), Some((exe, ""))) => (exe.to_string(), Ok(())),
                (Some(1), Some((exe, reason))) => (exe.to_string(), Err(reason.to_string())),
                _ => {
                    return Err(format!(
                        "the privileged argv check of {pid} failed ({}): {}",
                        out.status,
                        String::from_utf8_lossy(&out.stderr).trim()
                    ))
                }
            }
        } else {
            let (exe, argc, strings) = procargs(pid)?;
            (exe, check_argv(shape, argc, &strings))
        };
        process_info(self.command("/bin/ps"), pid, exe, argv)
    }

    fn table(&self) -> Result<Vec<Row>, String> {
        let out = self
            .command("/bin/ps")
            .args(["-A", "-ww", "-o", "pid=,ppid=,stat=,command="])
            .output()
            .map_err(|e| format!("ps: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "ps failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        parse_ps(&String::from_utf8_lossy(&out.stdout))
    }

    /// proc_pidpath, the path of the vnode the kernel executes for the pid,
    /// called without privilege: a process it refuses (another user's) stays
    /// unproven and so counts as a rebuild.
    fn executable(&self, pid: i32) -> Option<String> {
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the buffer is writable for the length passed.
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if n <= 0 {
            return None;
        }
        buf.truncate(n as usize);
        String::from_utf8(buf).ok()
    }
}

pub fn parse_lsof(text: &str) -> Result<Vec<Opener>, String> {
    let mut pid = None;
    let mut openers = Vec::new();
    for line in text.lines() {
        let (tag, value) = line.split_at(line.len().min(1));
        match tag {
            "p" => {
                pid = Some(
                    value
                        .parse::<i32>()
                        .map_err(|_| "lsof: a pid line did not parse".to_string())?,
                )
            }
            "f" => openers.push(Opener {
                pid: pid
                    .ok_or_else(|| "lsof: a descriptor line came before any pid".to_string())?,
                fd: value.to_string(),
            }),
            _ => return Err(format!("lsof: unexpected field {tag:?}")),
        }
    }
    openers.sort();
    Ok(openers)
}

pub fn parse_ps(text: &str) -> Result<Vec<Row>, String> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(n, line)| {
            let mut rest = line.trim_start();
            let mut field = || {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let (f, r) = rest.split_at(end);
                rest = r.trim_start();
                f.to_string()
            };
            let (pid, ppid, stat) = (field(), field(), field());
            Ok(Row {
                pid: pid
                    .parse()
                    .map_err(|_| format!("ps: row {} has no numeric pid", n + 1))?,
                ppid: ppid
                    .parse()
                    .map_err(|_| format!("ps: row {} has no numeric ppid", n + 1))?,
                stat,
                command: rest.to_string(),
            })
        })
        .collect()
}

/// Identity from ps, which reads the kernel's process record (proc_pidinfo
/// refuses another user's setuid process without privilege), and the
/// executable and argv from KERN_PROCARGS2. The start time is ps's lstart,
/// to the second: enough to tell the holder from any later process that
/// reuses its pid.
fn process_info(
    ps: Command,
    pid: i32,
    exe: String,
    argv: Result<(), String>,
) -> Result<Proc, String> {
    let mut ps = ps;
    let out = ps
        .env("LC_ALL", "C")
        .args([
            "-ww",
            "-o",
            "pid=,ppid=,ruid=,uid=,stat=,lstart=",
            "-p",
            &pid.to_string(),
        ])
        .output()
        .map_err(|e| format!("ps: {e}"))?;
    if !out.status.success() {
        return Err(format!("process {pid} not found ({})", out.status));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let f: Vec<&str> = text.split_whitespace().collect();
    if f.len() != 10 || f[0] != pid.to_string() {
        return Err(format!("unexpected ps output for {pid}"));
    }
    let num = |s: &str| {
        s.parse::<u32>()
            .map_err(|_| format!("unexpected ps field {s:?}"))
    };
    Ok(Proc {
        pid,
        ppid: num(f[1])? as i32,
        ruid: num(f[2])?,
        euid: num(f[3])?,
        start: f[5..].join(" "),
        zombie: f[4].starts_with('Z'),
        exe,
        argv,
    })
}

/// KERN_PROCARGS2: argc, the exec path, NUL padding, then argv and environ.
/// Only argc + EXTRA_STRINGS strings are kept, and none is ever printed.
fn procargs(pid: i32) -> Result<(String, usize, Vec<String>), String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let mut argmax: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    // SAFETY: argmax is a c_int and size its length.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&mut argmax as *mut libc::c_int).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return Err(format!(
            "sysctl KERN_ARGMAX: {}",
            io::Error::last_os_error()
        ));
    }
    let mut buf = vec![0u8; argmax as usize];
    let mut size = buf.len();
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // SAFETY: buf has `size` bytes.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return Err(format!(
            "sysctl KERN_PROCARGS2({pid}): {}",
            io::Error::last_os_error()
        ));
    }
    buf.truncate(size);
    parse_procargs(&buf)
}

pub fn parse_procargs(buf: &[u8]) -> Result<(String, usize, Vec<String>), String> {
    if buf.len() < 4 {
        return Err("short KERN_PROCARGS2 buffer".into());
    }
    let argc = i32::from_ne_bytes(buf[..4].try_into().unwrap());
    let argc = usize::try_from(argc).map_err(|_| "negative argc".to_string())?;
    let rest = &buf[4..];
    let exec_end = rest.iter().position(|&b| b == 0).ok_or("no exec path")?;
    let exe = String::from_utf8_lossy(&rest[..exec_end]).into_owned();
    let rest = &rest[exec_end..];
    let start = rest.iter().position(|&b| b != 0).unwrap_or(rest.len());
    let strings = rest[start..]
        .split(|&b| b == 0)
        .take(argc + EXTRA_STRINGS)
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    Ok((exe, argc, strings))
}

/// The argv a holder must have.
#[derive(Debug, Clone)]
pub enum ArgvShape {
    /// rebuild.sh's `/usr/bin/sudo -A --preserve-env=A,B,… \
    /// /run/current-system/sw/bin/darwin-rebuild switch --impure --flake \
    /// path:<absolute>#<host>`, with the --preserve-env list either intact or
    /// split in place at its commas (as sudo leaves it).
    RebuildSudo,
    Exact(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Policy {
    pub exe: String,
    pub euid: u32,
    pub ppid: i32,
    pub argv: ArgvShape,
    /// The holder's descriptor on the lock.
    pub fd: String,
    /// A live process whose command contains any of these is a rebuild client
    /// or an activation, and refuses recovery...
    pub markers: Vec<String>,
    /// ...unless the kernel runs one of these images for it: programs that
    /// only read a file and never execute one, so a marker in their argv is a
    /// file they read (`tail -f …/rebuild.sh`), not a rebuild they run. An
    /// opener of the lock is refused by the opener checks whatever its image.
    pub readers: Vec<String>,
}

impl Policy {
    pub fn rebuild_sudo() -> Self {
        Policy {
            exe: "/usr/bin/sudo".into(),
            euid: 0,
            ppid: 1,
            argv: ArgvShape::RebuildSudo,
            fd: "9".into(),
            markers: [
                "rebuild.sh",
                "update.sh",
                "rebuild-lock.sh",
                "nixup",
                "darwin-rebuild",
                "-darwin-system-",
                "-home-manager-generation",
                "activate-user",
            ]
            .map(String::from)
            .to_vec(),
            readers: vec!["/usr/bin/tail".into()],
        }
    }
}

fn is_env_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Error messages name positions and counts only, never the strings: past
/// argc they are the process's environment.
pub fn check_argv(shape: &ArgvShape, argc: usize, strings: &[String]) -> Result<(), String> {
    let expected = match shape {
        ArgvShape::Exact(v) => {
            if argc != v.len() {
                return Err(format!("argc {argc}, expected {}", v.len()));
            }
            v.clone()
        }
        ArgvShape::RebuildSudo => return check_rebuild_sudo(argc, strings),
    };
    for (i, want) in expected.iter().enumerate() {
        if strings.get(i) != Some(want) {
            return Err(format!("argument {i} differs from the expected command"));
        }
    }
    Ok(())
}

/// rebuild.sh's command always has argc 8: sudo, -A, --preserve-env=LIST,
/// darwin-rebuild, switch, --impure, --flake, path:<absolute>#<host>. sudo
/// splits LIST in place at its commas, so the names may follow as separate
/// strings. The kernel's record of the orphaned front-end measured on
/// 2026-12-12 ends right after darwin-rebuild (197 bytes, argc 8, no
/// environment), so that exact cut is accepted too, and nothing shorter.
fn check_rebuild_sudo(argc: usize, strings: &[String]) -> Result<(), String> {
    if argc != 8 {
        return Err(format!("argc {argc}, the rebuild sudo command has 8"));
    }
    let get = |i: usize| strings.get(i).map(String::as_str);
    if get(0) != Some("/usr/bin/sudo") || get(1) != Some("-A") {
        return Err("arguments 0-1 are not /usr/bin/sudo -A".into());
    }
    let list = get(2)
        .and_then(|a| a.strip_prefix("--preserve-env="))
        .ok_or("argument 2 is not --preserve-env=")?;
    if !list.split(',').all(is_env_name) {
        return Err("argument 2 names something other than environment variables".into());
    }
    let mut next = 3;
    if !list.contains(',') {
        while get(next).is_some_and(is_env_name) {
            next += 1;
        }
    }
    if get(next) != Some("/run/current-system/sw/bin/darwin-rebuild") {
        return Err(format!("argument {next} is not darwin-rebuild"));
    }
    let tail = &strings[next + 1..];
    if tail.is_empty() || (tail.len() == 1 && tail[0].is_empty()) {
        return Ok(());
    }
    if tail.len() < 4 || tail[..3] != ["switch", "--impure", "--flake"] {
        return Err("the arguments after darwin-rebuild are not switch --impure --flake".into());
    }
    let (source, host) = tail[3]
        .strip_prefix("path:/")
        .and_then(|f| f.rsplit_once('#'))
        .ok_or("the flake argument is not path:/<absolute>#<host>")?;
    if source.is_empty() || host.is_empty() || host.contains('/') {
        return Err("the flake argument is not path:/<absolute>#<host>".into());
    }
    Ok(())
}

pub fn check_holder(p: &Proc, uid: u32, policy: &Policy) -> Result<(), String> {
    let mut problems = Vec::new();
    if p.zombie {
        problems.push("is a zombie".to_string());
    }
    if p.exe != policy.exe {
        problems.push(format!("runs {}, not {}", p.exe, policy.exe));
    }
    if p.ppid != policy.ppid {
        problems.push(format!("has parent {}, not {}", p.ppid, policy.ppid));
    }
    if p.ruid != uid {
        problems.push(format!("has real uid {}, not {uid}", p.ruid));
    }
    if p.euid != policy.euid {
        problems.push(format!("has effective uid {}, not {}", p.euid, policy.euid));
    }
    if let Err(e) = &p.argv {
        problems.push(e.clone());
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("holder {}: {}", p.pid, problems.join("; ")))
    }
}

/// The holder's children must be exactly one zombie.
pub fn check_children(rows: &[Row], holder: i32) -> Result<(), String> {
    let children: Vec<&Row> = rows.iter().filter(|r| r.ppid == holder).collect();
    if children.len() != 1 || !children[0].stat.starts_with('Z') {
        let shown: Vec<String> = children
            .iter()
            .map(|r| format!("{} ({})", r.pid, r.stat))
            .collect();
        return Err(format!(
            "holder {holder} must have exactly one child, a zombie; it has [{}]",
            shown.join(", ")
        ));
    }
    Ok(())
}

/// No live rebuild client or activation may exist, apart from the holder,
/// its children, the pids in `allowed`, and processes whose kernel-reported
/// image is a listed reader. An image that cannot be proven counts as a
/// rebuild. Only pids are reported: the commands come from a privileged ps.
pub fn check_foreign(
    rows: &[Row],
    holder: i32,
    allowed: &[i32],
    policy: &Policy,
    executable: &dyn Fn(i32) -> Option<String>,
) -> Result<(), String> {
    let foreign: Vec<String> = rows
        .iter()
        .filter(|r| r.pid != holder && r.ppid != holder && !allowed.contains(&r.pid))
        .filter(|r| !r.stat.starts_with('Z'))
        .filter(|r| {
            policy
                .markers
                .iter()
                .any(|m| r.command.contains(m.as_str()))
        })
        .filter(|r| !executable(r.pid).is_some_and(|exe| policy.readers.contains(&exe)))
        .map(|r| r.pid.to_string())
        .collect();
    if !foreign.is_empty() {
        return Err(format!(
            "rebuild or activation processes are running: pids {}",
            foreign.join(", ")
        ));
    }
    Ok(())
}

pub fn check_openers(found: &[Opener], expected: &[Opener], what: &str) -> Result<(), String> {
    let mut want = expected.to_vec();
    want.sort();
    if found != want.as_slice() {
        return Err(format!(
            "{what} is open by {found:?}, expected exactly {want:?}"
        ));
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    NotHeld,
    Eligible,
    Recovered { stale: PathBuf },
}

/// Test hook: fail at a named point of the mutation, to exercise rollback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FailAt {
    None,
    AfterFence,
    AfterLink,
    PanicAfterLink,
}

pub struct Plan<'a> {
    pub lock: PathBuf,
    pub holder: i32,
    pub policy: Policy,
    pub evidence: &'a dyn Evidence,
    pub uid: u32,
    pub apply: bool,
    pub poll: Duration,
    /// After the swap, how many unclean checks to hold through before giving
    /// up; None holds until clean (the live tool), Some(n) is for tests.
    pub hold_limit: Option<u32>,
    pub fail_at: FailAt,
}

fn sibling(lock: &Path, suffix: &str) -> PathBuf {
    let mut name = lock.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    lock.with_file_name(name)
}

fn flock(file: &File, op: libc::c_int) -> io::Result<()> {
    // SAFETY: a valid descriptor owned by `file`.
    if unsafe { libc::flock(file.as_raw_fd(), op) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn fchmod(file: &File, mode: u32) -> io::Result<()> {
    // SAFETY: a valid descriptor owned by `file`.
    if unsafe { libc::fchmod(file.as_raw_fd(), mode as libc::mode_t) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn same_inode(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

fn lstat(path: &Path) -> Result<fs::Metadata, String> {
    fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn err<T>(e: impl std::fmt::Display) -> Result<T, String> {
    Err(e.to_string())
}

/// Block HUP, INT, QUIT and TERM for this thread until dropped.
struct SignalsBlocked(libc::sigset_t);

impl SignalsBlocked {
    fn new() -> Self {
        // SAFETY: plain sigset manipulation on owned values.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            for s in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM] {
                libc::sigaddset(&mut set, s);
            }
            let mut old: libc::sigset_t = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, &mut old);
            SignalsBlocked(old)
        }
    }
}

impl Drop for SignalsBlocked {
    fn drop(&mut self) {
        // SAFETY: restores the mask saved in new().
        unsafe {
            libc::pthread_sigmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut());
        }
    }
}

/// What the mutation has done so far, undone on an error or a panic before
/// the swap: the original mode back, and only names this tool created, while
/// they still name what it created.
struct Undo<'a> {
    lock: &'a Path,
    pin: &'a File,
    pinned: &'a fs::Metadata,
    mode: u32,
    successor: &'a File,
    successor_path: &'a Path,
    fenced: bool,
    stale: Option<PathBuf>,
    armed: bool,
}

impl Undo<'_> {
    fn rollback(&mut self) -> String {
        self.armed = false;
        let mut notes = Vec::new();
        if self.fenced {
            match fchmod(self.pin, self.mode) {
                Ok(()) => notes.push(format!("mode {:o} restored", self.mode)),
                Err(e) => notes.push(format!("RESTORING MODE {:o} FAILED: {e}", self.mode)),
            }
        }
        if let Some(name) = &self.stale {
            let names_pin = |p: &Path| {
                lstat(p)
                    .map(|m| same_inode(&m, self.pinned))
                    .unwrap_or(false)
            };
            if names_pin(name) && names_pin(self.lock) {
                match fs::remove_file(name) {
                    Ok(()) => notes.push("stale name removed".into()),
                    Err(e) => notes.push(format!("REMOVING {} FAILED: {e}", name.display())),
                }
            } else {
                notes.push(format!(
                    "LEFT {} IN PLACE: it no longer names the pinned inode",
                    name.display()
                ));
            }
        }
        let own_successor = self
            .successor
            .metadata()
            .ok()
            .zip(lstat(self.successor_path).ok())
            .is_some_and(|(a, b)| same_inode(&a, &b));
        if own_successor {
            match fs::remove_file(self.successor_path) {
                Ok(()) => notes.push("successor removed".into()),
                Err(e) => notes.push(format!(
                    "REMOVING {} FAILED: {e}",
                    self.successor_path.display()
                )),
            }
        }
        notes.join(", ")
    }
}

impl Drop for Undo<'_> {
    fn drop(&mut self) {
        if self.armed {
            let notes = self.rollback();
            say!("    rolled back after a panic: {notes}");
        }
    }
}

impl Plan<'_> {
    fn fd_of(file: &File) -> String {
        file.as_raw_fd().to_string()
    }

    /// The holder, re-read and compared with the identity recorded first.
    fn holder_unchanged(&self, first: &Proc) -> Result<(), String> {
        let now = self.evidence.process(self.holder, &self.policy.argv)?;
        check_holder(&now, self.uid, &self.policy)?;
        if now.start != first.start {
            return err(format!(
                "holder {} started at {:?}, not {:?}: a different process",
                self.holder, now.start, first.start
            ));
        }
        Ok(())
    }

    /// Everything that must hold at every check before the swap: the old
    /// inode's openers are exactly the holder and this tool's pin, the path
    /// still names it, the holder is unchanged with one zombie child, and no
    /// rebuild or activation process exists.
    fn evidence(&self, pin: &File, first: &Proc, phase: &str) -> Result<(), String> {
        let own = std::process::id() as i32;
        let expected = [
            Opener {
                pid: self.holder,
                fd: self.policy.fd.clone(),
            },
            Opener {
                pid: own,
                fd: Self::fd_of(pin),
            },
        ];
        let found = self.evidence.openers(&self.lock)?;
        check_openers(&found, &expected, &format!("the old lock inode ({phase})"))?;
        let pinned = pin.metadata().map_err(|e| e.to_string())?;
        if !same_inode(&lstat(&self.lock)?, &pinned) {
            return err(format!(
                "{} no longer names the pinned inode ({phase})",
                self.lock.display()
            ));
        }
        self.holder_unchanged(first)?;
        let rows = self.evidence.table()?;
        check_children(&rows, self.holder)?;
        check_foreign(&rows, self.holder, &[own], &self.policy, &|p| {
            self.evidence.executable(p)
        })?;
        say!("    evidence clean ({phase})");
        Ok(())
    }

    /// After the swap the question is whether anything but the holder can
    /// still take the old inode, and whether anything else is running. The
    /// fence stops new unprivileged opens, so the old inode's openers must be
    /// this tool's pin and, unless it has since exited (which releases the
    /// old inode harmlessly), the holder. Processes holding the new path,
    /// that is rebuilds waiting on the successor, are expected: they
    /// serialise normally after the release. Any other rebuild or activation
    /// process keeps the successor held.
    fn after_swap(
        &self,
        stale: &Path,
        pin: &File,
        pinned: &fs::Metadata,
        successor: &File,
    ) -> Result<(), String> {
        let own = std::process::id() as i32;
        let successor_meta = successor.metadata().map_err(|e| e.to_string())?;
        if !same_inode(&lstat(&self.lock)?, &successor_meta) {
            return err(format!(
                "{} no longer names the successor",
                self.lock.display()
            ));
        }
        if !same_inode(&lstat(stale)?, pinned) {
            return err(format!("{} no longer names the old inode", stale.display()));
        }
        let pin_opener = Opener {
            pid: own,
            fd: Self::fd_of(pin),
        };
        let holder_opener = Opener {
            pid: self.holder,
            fd: self.policy.fd.clone(),
        };
        let old = self.evidence.openers(stale)?;
        if old.iter().any(|o| *o != pin_opener && *o != holder_opener) || !old.contains(&pin_opener)
        {
            return err(format!(
                "the old lock inode (swapped) is open by {old:?}; only the holder and this tool may have it"
            ));
        }
        let new = self.evidence.openers(&self.lock)?;
        if !new.contains(&Opener {
            pid: own,
            fd: Self::fd_of(successor),
        }) {
            return err("this tool no longer holds the successor");
        }
        let mut allowed: Vec<i32> = new.iter().map(|o| o.pid).collect();
        allowed.push(own);
        check_foreign(
            &self.evidence.table()?,
            self.holder,
            &allowed,
            &self.policy,
            &|p| self.evidence.executable(p),
        )?;
        if !old.contains(&holder_opener) {
            say!("    the holder has released the old inode");
        }
        let waiters: Vec<i32> = new.iter().map(|o| o.pid).filter(|&p| p != own).collect();
        if !waiters.is_empty() {
            say!("    rebuilds waiting on the new lock (they proceed after release): {waiters:?}");
        }
        say!("    evidence clean (swapped)");
        Ok(())
    }

    pub fn run(&self) -> Result<Outcome, String> {
        let lock = &self.lock;
        let own = std::process::id() as i32;

        // 1. Serialise recoveries.
        let _recovery = if self.apply {
            let path = sibling(lock, ".recovery");
            let f = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            flock(&f, libc::LOCK_EX | libc::LOCK_NB)
                .map_err(|e| format!("another recovery holds {}: {e}", path.display()))?;
            Some(f)
        } else {
            None
        };

        // 2. Pin the lock path's inode.
        let before = lstat(lock)?;
        if !before.file_type().is_file() {
            return err(format!("{} is not a regular file", lock.display()));
        }
        if before.uid() != self.uid || before.nlink() != 1 {
            return err(format!(
                "{} must be owned by uid {} with one link; it has uid {} and {} links",
                lock.display(),
                self.uid,
                before.uid(),
                before.nlink()
            ));
        }
        let pin = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(lock)
            .map_err(|e| format!("{}: {e}", lock.display()))?;
        let pinned = pin.metadata().map_err(|e| e.to_string())?;
        if !same_inode(&before, &pinned) || pinned.nlink() != 1 {
            return err(format!(
                "{} changed while it was being opened",
                lock.display()
            ));
        }
        let mode = pinned.mode() & 0o7777;
        say!(
            "==> Lock {} inode {} mode {:o}",
            lock.display(),
            pinned.ino(),
            mode
        );
        match flock(&pin, libc::LOCK_EX | libc::LOCK_NB) {
            Ok(()) => {
                flock(&pin, libc::LOCK_UN).map_err(|e| e.to_string())?;
                say!("    the lock is free: nothing to recover");
                return Ok(Outcome::NotHeld);
            }
            Err(e) if e.raw_os_error() == Some(libc::EWOULDBLOCK) => {}
            Err(e) => return err(format!("probing the lock: {e}")),
        }

        let first = self.evidence.process(self.holder, &self.policy.argv)?;
        check_holder(&first, self.uid, &self.policy)?;
        say!(
            "    holder {} matches the orphaned rebuild sudo, started {:?}",
            self.holder,
            first.start
        );
        self.evidence(&pin, &first, "initial")?;
        if !self.apply {
            say!("==> Eligible for recovery. Nothing was changed; rerun with --apply to recover.");
            return Ok(Outcome::Eligible);
        }

        // HUP, INT, QUIT and TERM stay blocked until the new lock is released
        // on clean evidence: a session teardown cannot cut the mutation short
        // or release the successor early. Only SIGKILL can.
        let _blocked = SignalsBlocked::new();

        // 3. The successor, locked before the old inode is touched.
        let successor_path = sibling(lock, ".successor");
        let successor = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(mode)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&successor_path)
            .map_err(|e| {
                format!(
                    "{}: {e} (a leftover from an interrupted recovery?)",
                    successor_path.display()
                )
            })?;
        let mut undo = Undo {
            lock,
            pin: &pin,
            pinned: &pinned,
            mode,
            successor: &successor,
            successor_path: &successor_path,
            fenced: false,
            stale: None,
            armed: true,
        };

        let result = (|| -> Result<PathBuf, String> {
            fchmod(&successor, mode).map_err(|e| e.to_string())?;
            flock(&successor, libc::LOCK_EX | libc::LOCK_NB)
                .map_err(|e| format!("locking the successor: {e}"))?;
            let s = successor.metadata().map_err(|e| e.to_string())?;
            if s.dev() != pinned.dev()
                || s.nlink() != 1
                || s.uid() != self.uid
                || s.mode() & 0o7777 != mode
            {
                return err(
                    "the successor is not a single-link file of this user, mode and filesystem",
                );
            }
            check_openers(
                &self.evidence.openers(&successor_path)?,
                &[Opener {
                    pid: own,
                    fd: Self::fd_of(&successor),
                }],
                "the successor",
            )?;
            say!("    successor {} locked", successor_path.display());
            self.evidence(&pin, &first, "successor locked")?;

            // 4. Fence the old inode.
            fchmod(&pin, 0).map_err(|e| format!("fencing: {e}"))?;
            undo.fenced = true;
            if pin.metadata().map_err(|e| e.to_string())?.mode() & 0o7777 != 0 {
                return err("the fence did not take");
            }
            say!("    old inode fenced (mode 000)");
            if self.fail_at == FailAt::AfterFence {
                return err("injected failure after the fence");
            }
            self.evidence(&pin, &first, "fenced")?;

            // 5. Keep the old inode under a stale name.
            let name = sibling(lock, &format!(".stale-{}", self.holder));
            fs::hard_link(lock, &name).map_err(|e| format!("{}: {e}", name.display()))?;
            undo.stale = Some(name.clone());
            if !same_inode(&lstat(&name)?, &pinned)
                || pin.metadata().map_err(|e| e.to_string())?.nlink() != 2
            {
                return err("the stale name does not hold exactly the pinned inode");
            }
            match self.fail_at {
                FailAt::AfterLink => return err("injected failure after the link"),
                FailAt::PanicAfterLink => panic!("injected panic after the link"),
                _ => {}
            }
            self.evidence(&pin, &first, "linked")?;

            // 6. The swap: atomic, and the path never names an unlocked inode.
            let named = lstat(&successor_path)?;
            if !same_inode(&named, &s) || named.nlink() != 1 {
                return err("the successor name no longer names the locked successor alone");
            }
            fs::rename(&successor_path, lock).map_err(|e| format!("rename: {e}"))?;
            Ok(name)
        })();

        let stale = match result {
            Ok(stale) => {
                undo.armed = false;
                stale
            }
            Err(e) => {
                let notes = undo.rollback();
                return err(format!("{e}\n    rolled back: {notes}"));
            }
        };
        say!(
            "    swapped: {} names the locked successor; old inode kept as {}",
            lock.display(),
            stale.display()
        );

        // 7. Release only on clean evidence. Every failure here, including
        // one reading metadata, keeps holding.
        let mut unclean = 0;
        while let Err(e) = self.after_swap(&stale, &pin, &pinned, &successor) {
            unclean += 1;
            say!("    HOLDING the new lock: {e}");
            if self.hold_limit.is_some_and(|n| unclean >= n) {
                return err(format!("evidence still unclean after the swap: {e}"));
            }
            thread::sleep(self.poll);
        }
        drop(undo);
        drop(successor);
        say!("==> Recovered: the rebuild lock is free on a new inode.");
        Ok(Outcome::Recovered { stale })
    }
}

/// `--check-holder-argv PID`, the read-only mode run as root: read the
/// process's KERN_PROCARGS2, check the rebuild sudo shape here, and print
/// only `<exe>\t` (exit 0) or `<exe>\t<reason>` (exit 1). `<exe>` is
/// /usr/bin/sudo or `other`; reasons name positions, never strings.
fn check_holder_argv(pid: &str) -> i32 {
    let Ok(pid) = pid.parse::<i32>() else {
        return 2;
    };
    let (exe, argc, strings) = match procargs(pid) {
        Ok(found) => found,
        Err(e) => {
            complain!("{e}");
            return 2;
        }
    };
    let exe = if exe == "/usr/bin/sudo" {
        exe
    } else {
        "other".into()
    };
    match check_rebuild_sudo(argc, &strings) {
        Ok(()) => {
            say!("{exe}\t");
            0
        }
        Err(reason) => {
            say!("{exe}\t{reason}");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 2 && args[0] == "--check-holder-argv" {
        std::process::exit(check_holder_argv(&args[1]));
    }
    let mut holder = None;
    let mut apply = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--apply" => apply = true,
            "--holder" => holder = it.next().and_then(|p| p.parse::<i32>().ok()),
            _ => holder = None,
        }
    }
    let Some(holder) = holder.filter(|&p| p > 1) else {
        complain!("usage: rebuild-lock-recover --holder <pid> [--apply]");
        std::process::exit(2);
    };
    let home = std::env::var_os("HOME").expect("HOME is set");
    let lock = Path::new(&home).join("Library/Caches/nix-config-rebuild.lock");
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    let system = System { privileged: true };
    let plan = Plan {
        lock,
        holder,
        policy: Policy::rebuild_sudo(),
        evidence: &system,
        uid,
        apply,
        poll: Duration::from_secs(5),
        hold_limit: None,
        fail_at: FailAt::None,
    };
    match plan.run() {
        Ok(_) => {}
        Err(e) => {
            complain!("REFUSED: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests;
