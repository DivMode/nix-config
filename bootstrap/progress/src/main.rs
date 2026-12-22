mod progress;
#[cfg(test)]
mod tests;

use progress::{Outcome, Progress};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ATTEMPT: &str = "/private/var/db/nix-config-bootstrap/progress";
const DONE: &str = "/private/var/db/nix-config-bootstrap/done";
const LOG: &str = "/var/log/nix-config-bootstrap.log";
const COMMANDS: &str = "/Library/Management/nix-config/ui/commands";
const DIALOG: &str = "/Library/Application Support/Dialog/Dialog.app/Contents/MacOS/Dialog";
const XCODE: &str = "/Applications/Xcode.app/Contents/Developer/usr/bin/xcodebuild";
const WARP: &str = "/Applications/Cloudflare WARP.app/Contents/Resources/CloudflareWARP";

struct Attempt {
    uid: u32,
    offset: u64,
    outcome: Outcome,
}

impl Attempt {
    fn parse(state: &str, changed: u64, now: u64, interval: u64) -> Option<Self> {
        let mut fields = state.split_whitespace();
        let uid = fields.next()?.parse().ok()?;
        let offset = fields.next()?.parse().ok()?;
        let started: u64 = fields.next()?.parse().ok()?;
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
            offset,
            outcome,
        })
    }

    fn read(interval: u64) -> io::Result<Option<Self>> {
        let mut file = File::open(ATTEMPT)?;
        let changed = file.metadata()?.mtime();
        let mut state = String::new();
        file.read_to_string(&mut state)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let Some(mut attempt) = Self::parse(&state, changed.max(0) as u64, now, interval) else {
            return Ok(None);
        };
        if attempt.uid < 501 || fs::metadata("/dev/console")?.uid() != attempt.uid {
            return Ok(None);
        }
        if Path::new(DONE).exists() {
            attempt.outcome = Outcome::Done;
        }
        Ok(Some(attempt))
    }
}

#[derive(Default)]
struct Reader {
    progress: Progress,
    partial: Vec<u8>,
}

impl Reader {
    fn drain(&mut self, input: &mut impl BufRead) -> io::Result<bool> {
        let mut active = false;
        loop {
            let bytes = input.fill_buf()?;
            if bytes.is_empty() {
                return Ok(active);
            }
            active = true;
            for part in bytes.split_inclusive(|&b| b == b'\n') {
                // Bound memory even for an unterminated line of build output.
                const LIMIT: usize = 64 * 1024;
                if self.partial.len() <= LIMIT {
                    self.partial.extend_from_slice(part);
                }
                if part.ends_with(b"\n") {
                    if self.partial.len() <= LIMIT {
                        if let Ok(line) = std::str::from_utf8(&self.partial) {
                            self.progress.observe(line.trim_end());
                        }
                    }
                    self.partial.clear();
                }
            }
            let len = bytes.len();
            input.consume(len);
        }
    }
}

struct Window {
    child: Child,
    file: File,
    previous: Vec<String>,
    launched: Instant,
}

fn dialog(uid: u32, requirement: &str) -> io::Result<Option<Command>> {
    if uid < 501
        || fs::metadata("/dev/console")?.uid() != uid
        || !Path::new(DIALOG).is_file()
        || !Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "-R", requirement, DIALOG])
            .status()?
            .success()
    {
        return Ok(None);
    }

    // asuser supplies the GUI namespace. Drop root before executing Dialog.
    let mut command = Command::new("/bin/launchctl");
    command.args([
        "asuser",
        &uid.to_string(),
        "/usr/bin/sudo",
        "-n",
        "-H",
        "-u",
        &format!("#{uid}"),
        "--",
        DIALOG,
    ]);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    Ok(Some(command))
}

impl Window {
    fn launch(uid: u32, requirement: &str, header: (&str, String)) -> io::Result<Option<Self>> {
        let Some(mut command) = dialog(uid, requirement)? else {
            return Ok(None);
        };
        // Only reuse our own regular file in the installer's protected
        // directory. Never truncate a link or change an unrelated file's mode.
        if let Ok(meta) = fs::symlink_metadata(COMMANDS) {
            if !meta.is_file() || meta.uid() != 0 || meta.nlink() != 1 || meta.mode() & 0o022 != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(COMMANDS)?;
        file.set_permissions(Permissions::from_mode(0o644))?;
        command.args([
            "--commandfile",
            COMMANDS,
            "--title",
            header.0,
            "--message",
            &header.1,
            "--button1text",
            "Setting up…",
            "--progress",
            &progress::REQUIRED.to_string(),
            "--width",
            "780",
            "--height",
            "660",
        ]);
        for title in progress::titles() {
            command.args(["--listitem", title]);
        }
        // Options without a value go last, as swiftDialog's own launcher puts
        // them (reorderArguments in dialogcli.swift). With this one before
        // --progress, Dialog 3.1.1 ran on macOS 27.3.1 without ever opening a
        // window.
        command.arg("--button1disabled");
        let child = command.stdout(Stdio::null()).spawn()?;
        Ok(Some(Self {
            child,
            file,
            previous: Vec::new(),
            launched: Instant::now(),
        }))
    }

    fn update(&mut self, commands: Vec<String>) -> io::Result<()> {
        let mut delta = String::new();
        for (index, line) in commands.iter().enumerate() {
            // Replay the initial state while the app opens its command file.
            if self.launched.elapsed().as_secs() < 4 || self.previous.get(index) != Some(line) {
                delta.push_str(line);
                delta.push('\n');
            }
        }
        self.file.write_all(delta.as_bytes())?;
        self.previous = commands;
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = writeln!(self.file, "quit:");
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let requirement = args.next().ok_or(io::ErrorKind::InvalidInput)?;
    let interval = args
        .next()
        .and_then(|arg| arg.parse::<u64>().ok())
        .filter(|&n| n > 0)
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut log = BufReader::new(File::open(LOG)?);
    let mut offset = None;
    let mut reader = Reader::default();
    let mut last_activity = Instant::now();
    let mut window: Option<Window> = None;
    let mut next_probe = Instant::now();
    while let Some(attempt) = Attempt::read(interval)? {
        if offset != Some(attempt.offset) {
            offset = Some(attempt.offset);
            log.seek(SeekFrom::Start(attempt.offset))?;
            reader = Reader::default();
            last_activity = Instant::now();
        }
        if reader.drain(&mut log)? {
            last_activity = Instant::now();
        }
        if let Some(ui) = &mut window {
            if let Some(status) = ui.child.try_wait()? {
                // Only the Done button's successful exit acknowledges setup.
                // A failed GUI launch can race the end of installation.
                if status.success() && attempt.outcome == Outcome::Done {
                    break;
                }
                window = None;
            }
        }
        let idle = last_activity.elapsed().as_secs();
        if window.is_none() && Instant::now() >= next_probe {
            let header = reader.progress.header(idle, attempt.outcome);
            match Window::launch(attempt.uid, &requirement, header) {
                Ok(opened) => window = opened,
                Err(err) => eprintln!("Setup window unavailable ({})", err.kind()),
            }
            next_probe = Instant::now() + Duration::from_secs(10);
        }
        if let Some(ui) = &mut window {
            let delivered =
                |path| fs::metadata(path).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0);
            reader.progress.warp_delivered = delivered(WARP);
            ui.update(
                reader
                    .progress
                    .commands(delivered(XCODE), idle, attempt.outcome),
            )?;
        } else if attempt.outcome == Outcome::Done {
            // Apple delivers Dialog independently. Keep the completion
            // message available until it arrives or the console user leaves.
            sleep(Duration::from_secs(10));
            continue;
        }
        sleep(Duration::from_secs(1));
    }
    Ok(())
}
