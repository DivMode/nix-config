//! Follows the setup log and the private setup state as root, and feeds the
//! setup window (src/bin/setup-window) through a pipe. Setup never waits for
//! either program.

mod nix;
mod progress;
#[cfg(test)]
mod tests;
mod text;

use nix::Running;
use progress::{Outcome, Progress};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const XCODE: &str = "/Applications/Xcode.app/Contents/Developer/usr/bin/xcodebuild";
/// modules/darwin/xcode.nix writes this once Xcode has all its parts.
const XCODE_READY: &str = "/private/var/db/nix-config-xcode-build";
/// Look at the processes only once the log has been silent this long.
const SILENT: u64 = 10;
const PROBE: Duration = Duration::from_secs(10);
/// A window that dies comes back this soon.
const REOPEN: Duration = Duration::from_secs(3);

struct Attempt {
    uid: u32,
    started: u64,
    outcome: Outcome,
    setup: u32,
}

impl Attempt {
    fn parse(state: &str, changed: u64, now: u64, interval: u64) -> Option<Self> {
        let mut fields = state.split_whitespace();
        let uid = fields.next()?.parse().ok()?;
        // Where the attempt's log begins, for readers before package 1.1.6.
        let started: u64 = fields.nth(1)?.parse().ok()?;
        let outcome = match fields.next()? {
            "running" => Outcome::Running,
            "failed" => {
                // StartInterval skips ticks during a long run. Count down to
                // the next tick, without sleeping in the bootstrap job.
                let remaining = interval - changed.saturating_sub(started) % interval;
                let elapsed = now.saturating_sub(changed);
                if elapsed > remaining + interval {
                    return None;
                }
                Outcome::Failed(remaining.saturating_sub(elapsed))
            }
            _ => return None,
        };
        Some(Self {
            uid,
            started,
            outcome,
            setup: fields.next()?.parse().ok()?,
        })
    }

    fn read(state: &Path, interval: u64) -> io::Result<Option<Self>> {
        let mut file = File::open(state.join("progress"))?;
        let changed = file.metadata()?.mtime();
        let mut fields = String::new();
        file.read_to_string(&mut fields)?;
        let Some(mut attempt) = Self::parse(&fields, changed.max(0) as u64, clock(), interval)
        else {
            return Ok(None);
        };
        if attempt.uid < 501 || fs::metadata("/dev/console")?.uid() != attempt.uid {
            return Ok(None);
        }
        if state.join("done").exists() {
            attempt.outcome = Outcome::Done;
        }
        Ok(Some(attempt))
    }
}

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Default)]
struct Reader {
    progress: Progress,
    /// All of it: most of setup can be over before anybody has an account.
    log: Option<BufReader<File>>,
    partial: Vec<u8>,
    /// When the last line was written, as far as the log says. It counts until
    /// this reader has caught up. From then on it is there when they come.
    written: Option<u64>,
    live: bool,
}

impl Reader {
    fn follow(&mut self, path: &Path, attempt: &Attempt, now: u64) -> io::Result<Outcome> {
        let mut log = match self.log.take() {
            Some(log) => log,
            None => BufReader::with_capacity(256 * 1024, File::open(path)?),
        };
        // Emptied in place: go on from its new start, and keep the steps so far.
        if log.get_ref().metadata()?.len() < log.stream_position()? {
            self.partial.clear();
            log.rewind()?;
        }
        self.drain(&mut log, now)?;
        self.log = Some(log);
        Ok(self.progress.settle(attempt.outcome, attempt.started, now))
    }

    fn line(&mut self, line: &str, now: u64) {
        // softwareupdate and curl leave a line open, and the time joins it.
        let (line, written) = match line.split_once("@setup at ") {
            Some((line, written)) => (line, written.parse().ok()),
            None => (line, None),
        };
        if let Some(started) = line.strip_prefix("@setup try ") {
            // The state file names an attempt by this time. A busy Mac reads the
            // line later, and the end of an attempt older than that is ignored.
            self.written = started.parse().ok();
            self.progress.begin(self.written.unwrap_or(now));
        } else if written.is_none() || !line.is_empty() {
            self.progress.observe(line, self.time(now));
        }
        self.written = written.or(self.written);
    }

    fn time(&self, now: u64) -> u64 {
        self.written.filter(|_| !self.live).unwrap_or(now)
    }

    fn drain(&mut self, input: &mut impl BufRead, now: u64) -> io::Result<()> {
        loop {
            let bytes = input.fill_buf()?;
            if bytes.is_empty() {
                self.live = true;
                return Ok(());
            }
            for part in bytes.split_inclusive(|&b| b == b'\n') {
                // Bound memory even for an unterminated line of build output.
                const LIMIT: usize = 64 * 1024;
                if self.partial.len() <= LIMIT {
                    self.partial.extend_from_slice(part);
                }
                if part.ends_with(b"\n") {
                    if self.partial.len() <= LIMIT {
                        let line = std::mem::take(&mut self.partial);
                        self.line(String::from_utf8_lossy(&line).trim_end(), now);
                    }
                    self.partial.clear();
                } else if !self.partial.starts_with(b"@") {
                    // softwareupdate and curl redraw how far they are with
                    // "\r" and end the line only when they have finished.
                    // Markers and Nix's events mean nothing until complete.
                    let text = self.partial.trim_ascii_end().len();
                    if let Some(at) = self.partial[..text].iter().rposition(|&b| b == b'\r') {
                        self.partial.drain(..at);
                    }
                    let line = String::from_utf8_lossy(&self.partial);
                    self.progress.redraw(&line, self.time(now));
                }
            }
            let len = bytes.len();
            input.consume(len);
        }
    }
}

/// The programs doing setup's work: its descendants that started nothing
/// themselves, from `ps -axo pid=,ppid=,etime=,comm=`. Names only, because
/// arguments can be private. Empty when setup itself is gone.
fn working(ps: &str, setup: u32) -> Vec<Running> {
    let processes: Vec<(u32, u32, u64, &str)> = ps
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim_start().split_once(char::is_whitespace)?;
            let (parent, rest) = rest.trim_start().split_once(char::is_whitespace)?;
            let (elapsed, command) = rest.trim_start().split_once(char::is_whitespace)?;
            // [[days-]hours:]minutes:seconds
            let (days, time) = elapsed.split_once('-').unwrap_or(("0", elapsed));
            let seconds = time.split(':').try_fold(0, |sum: u64, part| {
                Some(sum * 60 + part.parse::<u64>().ok()?)
            })?;
            Some((
                pid.parse().ok()?,
                parent.parse().ok()?,
                days.parse::<u64>().ok()? * 86400 + seconds,
                command.trim().rsplit('/').next()?,
            ))
        })
        .collect();
    let mut family: Vec<_> = processes.iter().filter(|p| p.0 == setup).collect();
    let mut leaves = Vec::new();
    while let Some(&(pid, _, seconds, name)) = family.pop() {
        let before = family.len();
        family.extend(processes.iter().filter(|p| p.1 == pid && p.0 != pid));
        if family.len() == before {
            leaves.push(Running {
                label: format!("Running {name}"),
                seconds,
                output: String::new(),
            });
        }
    }
    // The longest-running one first: that is what setup waits for.
    leaves.sort_by(|a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| a.label.cmp(&b.label))
    });
    leaves
}

/// One downloaded version of a file: a new one is a new inode.
type Version = (u64, i64, i64);

fn version(path: &Path) -> Option<Version> {
    let file = fs::metadata(path).ok()?;
    Some((file.ino(), file.mtime(), file.mtime_nsec()))
}

/// Whether the person took the Mac before it was ready. The file is for later
/// readers, and only root can write it. This reader also knows without it: a
/// full disk must not keep the Mac covered.
#[derive(Clone)]
struct Choice {
    now: Arc<AtomicBool>,
    file: PathBuf,
}

impl Choice {
    fn new(state: &Path) -> Self {
        Self {
            now: Arc::default(),
            file: state.join("taken"),
        }
    }

    fn taken(&self) -> bool {
        self.now.load(Ordering::Relaxed) || self.file.exists()
    }

    /// The button is all the window ever reports.
    fn listen(&self, window: impl Read) {
        let lines = BufReader::new(window).lines().map_while(Result::ok);
        for _ in lines.filter(|line| line == "released") {
            self.now.store(true, Ordering::Relaxed);
            if let Err(err) = File::create(&self.file) {
                eprintln!("Cannot keep the person's choice ({})", err.kind());
            }
        }
    }
}

struct Window {
    child: Child,
    pipe: ChildStdin,
    sent: [u64; Progress::NOTHING_SENT.len()],
    page: Option<Version>,
}

impl Window {
    /// `background` brings back only the Dock icon, after the person quit.
    /// Without a page the app shows its own.
    fn launch(
        uid: u32,
        choice: &Choice,
        app: &Path,
        background: bool,
        page: Option<(&Path, Version)>,
    ) -> io::Result<Option<Self>> {
        let executable =
            fs::metadata(app).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
        if uid < 501 || fs::metadata("/dev/console")?.uid() != uid || !executable {
            return Ok(None);
        }
        // asuser supplies the GUI namespace. Drop root before executing the app.
        // The pipe is private to the two programs, so no file holds the text.
        let mut child = Command::new("/bin/launchctl")
            .args(["asuser", &uid.to_string()])
            .args(["/usr/bin/sudo", "-n", "-H", "-u", &format!("#{uid}"), "--"])
            .arg(app)
            .args(background.then_some("--background"))
            .args(page.map(|(path, _)| path))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let pipe = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let words = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let choice = choice.clone();
        std::thread::spawn(move || choice.listen(words));
        Ok(Some(Self {
            child,
            pipe,
            sent: Progress::NOTHING_SENT,
            page: page.map(|(_, version)| version),
        }))
    }
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [state, log, app, page, interval] = args.as_slice() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let interval = interval
        .to_str()
        .and_then(|arg| arg.parse::<u64>().ok())
        .filter(|&n| n > 0)
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut reader = Reader::default();
    let choice = Choice::new(state);
    let mut window: Option<Window> = None;
    let mut next_launch = Instant::now();
    let mut background = false;
    // Main's page (run_main_copy in ../../../scripts/bootstrap.sh), unless a
    // window that showed it ended by itself.
    let mut refused = None;
    let mut processes = None;
    let mut next_probe = Instant::now();
    while let Some(attempt) = Attempt::read(state, interval)? {
        let now = clock();
        let outcome = reader.follow(log, &attempt, now)?;
        reader.progress.taken = choice.taken();
        let latest = version(page);
        if let Some(ui) = &mut window {
            if let Some(status) = ui.child.try_wait()? {
                // Only the button's successful exit acknowledges setup.
                // A failed GUI launch can race the end of installation.
                if status.success() && outcome == Outcome::Done {
                    break;
                }
                background = status.success();
                if !background {
                    refused = ui.page.or(refused);
                }
                window = None;
            } else if latest.is_some() && latest != ui.page && latest != refused {
                // An attempt brought a new page. The old window ends once it
                // no longer hears from here and sees the new one.
                window = None;
                next_launch = Instant::now();
            }
        }
        if window.is_none() && Instant::now() >= next_launch {
            let shown = latest
                .filter(|_| latest != refused)
                .map(|version| (page.as_path(), version));
            match Window::launch(attempt.uid, &choice, app, background, shown) {
                Ok(opened) => window = opened,
                Err(err) => eprintln!("Setup window unavailable ({})", err.kind()),
            }
            next_launch = Instant::now() + REOPEN;
        }
        if outcome != Outcome::Running || reader.progress.idle(now) < SILENT {
            processes = None;
        } else if processes.is_none() || Instant::now() >= next_probe {
            next_probe = Instant::now() + PROBE;
            processes = Command::new("/bin/ps")
                .args(["-axo", "pid=,ppid=,etime=,comm="])
                .output()
                .ok()
                .filter(|ps| ps.status.success())
                .map(|ps| working(&String::from_utf8_lossy(&ps.stdout), attempt.setup));
        }
        if let Some(ui) = &mut window {
            let xcode = match () {
                _ if !Path::new(XCODE).exists() => "coming",
                _ if !Path::new(XCODE_READY).exists() => "installed",
                _ => "ready",
            };
            let view =
                reader
                    .progress
                    .view(now, outcome, xcode, processes.as_deref(), &mut ui.sent);
            // A window that just went away is noticed above, on the next turn.
            let _ = writeln!(ui.pipe, "{view}");
        }
        sleep(Duration::from_secs(1));
    }
    Ok(())
}
