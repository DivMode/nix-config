//! Watches that files on the external drive still open (../volume-watch.nix).
//!
//!   volume-watch                 the status: as text in a terminal, else a dialog
//!   volume-watch status          the status as text; exit 0 healthy, 1 trouble,
//!                                2 when the watch itself has stopped
//!   volume-watch run --file F    one check, from launchd
//!
//! `run` starts `read` for a file on the drive and for one on the internal disk.
//! Only `read` ever touches the drive. Every other command, and `run` while
//! `read` hangs, uses the internal disk alone.

mod status;

use std::env;
use std::ffi::{CString, OsStr, c_char, c_int, c_long, c_void};
use std::fs::{self, File, TryLockError};
use std::io::{self, IsTerminal, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Output, Stdio};
use std::ptr;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use status::{Alert, Rules, State, Status};

/// The launchd job, as Home Manager labels it.
const LABEL: &str = "org.nix-community.home.volume-watch";
/// `run` writes at least once a minute while it works. After this the watch,
/// not the drive, is what has stopped.
const STALE_SECONDS: u64 = 180;
/// A dialog never outlives this, whoever is or is not at the screen.
const DIALOG_SECONDS: u64 = 4 * 60 * 60;

struct Options {
    command: String,
    words: Vec<String>,
    file: PathBuf,
    state: PathBuf,
    /// Report a check that has not returned by then.
    hang_after: Duration,
    /// End it by then.
    give_up: Duration,
    rules: Rules,
    /// What shows a dialog. The tests put their own program here.
    dialog: PathBuf,
    /// Leave macOS's permission check out. The tests' files need none.
    no_preflight: bool,
    /// Where macOS keeps that check. The tests have one with known answers.
    tcc: PathBuf,
}

fn options() -> Result<Options, String> {
    let mut options = Options {
        command: String::new(),
        words: Vec::new(),
        file: PathBuf::new(),
        state: env::home_dir()
            .ok_or("no home directory")?
            .join("Library/Application Support/volume-watch"),
        hang_after: Duration::from_secs(10),
        give_up: Duration::from_secs(600),
        // 45 s covers a hang, and two failures a minute apart.
        rules: Rules {
            alert_after: 45,
            cooldown: 900,
        },
        dialog: "/usr/bin/osascript".into(),
        no_preflight: false,
        tcc: "/System/Library/PrivateFrameworks/TCC.framework/TCC".into(),
    };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        let seconds = |text: String| {
            text.parse()
                .ok()
                .and_then(|s| Duration::try_from_secs_f64(s).ok())
                .ok_or(format!("not a number of seconds: {text}"))
        };
        match arg.as_str() {
            "--file" => options.file = value()?.into(),
            "--state" => options.state = value()?.into(),
            "--hang-after" => options.hang_after = seconds(value()?)?,
            "--give-up" => options.give_up = seconds(value()?)?,
            "--alert-after" => options.rules.alert_after = seconds(value()?)?.as_secs(),
            "--dialog" => options.dialog = value()?.into(),
            "--no-preflight" => options.no_preflight = true,
            "--tcc" => options.tcc = value()?.into(),
            _ if arg.starts_with("--") => return Err(format!("unknown option {arg}")),
            _ if options.command.is_empty() => options.command = arg,
            _ => options.words.push(arg),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let options = match options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("volume-watch: {error}");
            return ExitCode::from(64);
        }
    };
    let result = match options.command.as_str() {
        "" if io::stdout().is_terminal() => Ok(print_status(&options)),
        "" => open_window(&options),
        "status" => Ok(print_status(&options)),
        "window" => window(&options),
        "run" => run(&options),
        "read" => return read(&options),
        "alert" => alert(&options).inspect_err(|error| report_failure(&options, error)),
        other => {
            eprintln!("volume-watch: no command {other}; try `volume-watch status`");
            return ExitCode::from(64);
        }
    };
    result.unwrap_or_else(|error| {
        eprintln!("{} volume-watch: {error}", local_time(now(), "%F %T"));
        ExitCode::FAILURE
    })
}

// The check -----------------------------------------------------------------

/// A process that opens and reads one file.
struct Reader {
    child: Child,
    outcome: Option<State>,
}

impl Reader {
    fn start(options: &Options, file: &Path, preflight: bool, lock: &File) -> io::Result<Reader> {
        let mut command = Command::new(env::current_exe()?);
        command.arg("read").arg("--file").arg(file);
        command
            .arg("--give-up")
            .arg(options.give_up.as_secs_f64().to_string());
        command.arg("--tcc").arg(&options.tcc);
        if !preflight {
            command.arg("--no-preflight");
        }
        let child = command
            .env_clear()
            .current_dir("/")
            // The lock lasts until every reader is gone, even one that outlives
            // this process, so a second one can never join it in macOS's queue.
            .stdin(lock.try_clone()?)
            .stdout(Stdio::null())
            .spawn()?;
        Ok(Reader {
            child,
            outcome: None,
        })
    }

    fn poll(&mut self) -> io::Result<()> {
        if self.outcome.is_none()
            && let Some(status) = self.child.try_wait()?
        {
            self.outcome = Some(match status.code() {
                Some(0) => State::Healthy,
                Some(2) => State::Denied,
                Some(3) => State::Missing,
                Some(5) => State::Unchecked,
                Some(_) => State::Failed,
                // Ended while it waited.
                None => State::Stalled,
            });
        }
        Ok(())
    }

    fn stop(&mut self) {
        if self.outcome.is_none() {
            let _ = self.child.kill();
        }
    }
}

/// What to report, once there is something to report.
fn verdict(drive: Option<State>, internal: Option<State>, late: bool) -> Option<State> {
    match (drive, internal) {
        (Some(State::Healthy), _) => Some(State::Healthy),
        (Some(state), Some(State::Healthy)) => Some(state),
        (None, Some(State::Healthy)) => late.then_some(State::Stalled),
        (Some(_), Some(_)) => Some(State::MacSlow),
        _ => late.then_some(State::MacSlow),
    }
}

fn run(options: &Options) -> io::Result<ExitCode> {
    fs::create_dir_all(&options.state)?;
    let lock = File::create(options.state.join("lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            eprintln!(
                "{} an earlier check still waits; not starting another",
                local_time(now(), "%F %T")
            );
            return Ok(ExitCode::SUCCESS);
        }
        Err(TryLockError::Error(error)) => return Err(error),
    }
    let control = options.state.join("control");
    if !control.exists() {
        fs::write(
            &control,
            "volume-watch reads this to test the internal disk\n",
        )?;
    }

    let began = now();
    let start = Instant::now();
    let mut internal = Reader::start(options, &control, false, &lock)?;
    let mut drive = Reader::start(options, &options.file, !options.no_preflight, &lock)?;
    let mut reported: Option<Instant> = None;
    let mut stopped = false;
    loop {
        internal.poll()?;
        drive.poll()?;
        // Sleep does not count: this clock stops with the Mac.
        let waited = start.elapsed();
        let done = drive.outcome == Some(State::Healthy)
            || (drive.outcome.is_some() && internal.outcome.is_some());
        let state = verdict(
            drive.outcome,
            internal.outcome,
            waited >= options.hang_after,
        );
        if let Some(state) = state
            && (done || reported.is_none_or(|at| at.elapsed() >= options.hang_after))
        {
            record(options, state, began, waited)?;
            reported = Some(Instant::now());
        }
        if done {
            internal.stop();
            return Ok(ExitCode::SUCCESS);
        }
        // After this, wait for them to be gone however long that takes. The
        // next check starts only then.
        if waited >= options.give_up && !stopped {
            drive.stop();
            internal.stop();
            stopped = true;
        }
        thread::sleep((waited / 4).clamp(Duration::from_millis(2), Duration::from_millis(250)));
    }
}

fn record(options: &Options, state: State, began: u64, took: Duration) -> io::Result<()> {
    let mut previous = Status::load(&options.state);
    if let Some((since, error)) = take_failure(options) {
        eprintln!(
            "{} an alert was not shown: {error}",
            local_time(now(), "%F %T")
        );
        if let Some(status) = previous.as_mut().filter(|status| status.since == since) {
            status.alert_failed();
        }
    }
    let volume = options.file.parent().unwrap_or(Path::new("/"));
    let (mut status, alert) = Status::next(
        previous.as_ref(),
        &volume.to_string_lossy(),
        state,
        (began, now()),
        options.rules,
    );
    status.took_ms = took.as_millis() as u64;
    status.save(&options.state)?;
    if previous.is_none_or(|previous| previous.state != state) {
        eprintln!(
            "{} {}",
            local_time(status.checked, "%F %T"),
            describe(&status, status.checked).title
        );
    }
    let Some(alert) = alert else { return Ok(()) };
    let kind = match alert {
        Alert::Trouble => "trouble",
        Alert::Recovered => "recovered",
    };
    let since = status.since.to_string();
    if let Err(error) = detach(options, &["alert", kind, &since]) {
        eprintln!(
            "{} an alert was not shown: {error}",
            local_time(now(), "%F %T")
        );
        status.alert_failed();
        status.save(&options.state)?;
    }
    Ok(())
}

/// Opens and reads the file, and says how that went by its exit code.
fn read(options: &Options) -> ExitCode {
    // Its own deadline, for when `run` is no longer there to end it.
    unsafe { libc::alarm(options.give_up.as_secs() as u32 + 5) };
    if !options.no_preflight {
        match allowed(&options.tcc) {
            Some(true) => {}
            Some(false) => return ExitCode::from(2),
            None => return ExitCode::from(5),
        }
    }
    let result = File::open(&options.file).and_then(|mut file| file.read(&mut [0; 512]));
    let Err(error) = result else {
        return ExitCode::SUCCESS;
    };
    match error.kind() {
        io::ErrorKind::PermissionDenied => ExitCode::from(2),
        io::ErrorKind::NotFound => ExitCode::from(3),
        _ => {
            eprintln!("{}: {error}", options.file.display());
            ExitCode::from(4)
        }
    }
}

/// Whether macOS already lets this process use external drives. Opening a file
/// there without that would raise the very question that stalls a Mac nobody
/// is looking at. TCCAccessPreflight only looks the answer up. Tried on macOS
/// 27.0, 2026-12-26: for a program started from an app it gave that app's
/// grants, 0 for one it had, 1 for one it was refused, 2 for one never asked.
///
/// It is not a public function. Nothing when it is ever gone.
fn allowed(library: &Path) -> Option<bool> {
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            text: *const c_char,
            encoding: u32,
        ) -> *const c_void;
    }
    const UTF8: u32 = 0x0800_0100;
    type Preflight = unsafe extern "C" fn(*const c_void, *const c_void) -> c_int;

    let library = CString::new(library.as_os_str().as_bytes()).ok()?;
    unsafe {
        let library = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY);
        if library.is_null() {
            return None;
        }
        let symbol = libc::dlsym(library, c"TCCAccessPreflight".as_ptr());
        if symbol.is_null() {
            return None;
        }
        let preflight: Preflight = std::mem::transmute(symbol);
        for service in [
            c"kTCCServiceSystemPolicyRemovableVolumes",
            c"kTCCServiceSystemPolicyAllFiles",
        ] {
            let service = CFStringCreateWithCString(ptr::null(), service.as_ptr(), UTF8);
            if service.is_null() {
                return None;
            }
            if preflight(service, ptr::null()) == 0 {
                return Some(true);
            }
        }
        Some(false)
    }
}

// What people see -----------------------------------------------------------

struct Report {
    title: String,
    text: String,
    /// What is only true now, so not for an alert, which can stay for hours.
    now: String,
    code: u8,
}

fn describe(status: &Status, now: u64) -> Report {
    let name = Path::new(&status.volume)
        .file_name()
        .unwrap_or(OsStr::new("external"))
        .to_string_lossy();
    let since = local_time(status.since, "%b %e, %H:%M");
    let (title, advice) = match status.state {
        State::Healthy => (
            format!("The {name} drive is working"),
            format!("A file on it opened in {} ms.", status.took_ms),
        ),
        State::Stalled => (
            format!("A check of the {name} drive gets no answer"),
            "Either macOS has not said whether the check may open a file there, or opening it does \
             not finish. Other programs that use the drive may be waiting too. In earlier cases \
             macOS was waiting for an answer to a permission question on this Mac's screen.\n\n\
             1. Look for that question, also behind other windows.\n\
             2. Read which app asks, and for what. Click Allow only if you expect that app to \
             need it, otherwise Don't Allow.\n\
             3. Look again: there can be a second question.\n\n\
             After the last answer the programs should continue by themselves, which can take \
             many minutes. Leave the drive plugged in meanwhile."
                .to_owned(),
        ),
        State::Denied => (
            format!("The watch was not allowed to read the {name} drive"),
            "macOS said no to this check, which did not ask anyone to change that. So the watch \
             does not know whether the drive answers, and this says nothing about other programs. \
             Find out why before you change a permission: an agent can look at the log, \
             ~/Library/Logs/volume-watch.log."
                .to_owned(),
        ),
        State::Unchecked => (
            format!("The watch cannot check the {name} drive"),
            "It could not ask macOS whether it may open a file there, so it did not try. That is a \
             fault of the watch. It says nothing about the drive or about any permission. An agent \
             can repair the watch."
                .to_owned(),
        ),
        State::Missing => (
            format!("The {name} drive is not there"),
            "It is not connected, or the marker file that the watch reads is gone. Check that \
             the drive shows in Finder, then its cable and power."
                .to_owned(),
        ),
        State::Failed => (
            format!("The {name} drive gives errors"),
            "A file on it did not open. The error is in ~/Library/Logs/volume-watch.log. Do not \
             repair or erase the drive before its backup is checked."
                .to_owned(),
        ),
        State::MacSlow => (
            "This Mac is slow to open any file".to_owned(),
            format!(
                "A file on its internal disk did not open in time either, so this may not \
                 be about the {name} drive. Activity Monitor shows what keeps the Mac busy."
            ),
        ),
    };
    let age = now.abs_diff(status.checked);
    let mut now_text = format!("\nLast checked {} ago.", span(age));
    let mut text = format!("{title}.\n{advice}");
    if status.state != State::Healthy {
        text = format!("{title}.\nSince {since}.\n\n{advice}");
        let lasted = span(now.saturating_sub(status.since));
        now_text = format!("\nIt has lasted {lasted}. Last checked {} ago.", span(age));
    }
    if let Some((state, from, until)) = status.last {
        text += &format!(
            "\n\nLast trouble: {}, from {} to {}.",
            state.name(),
            local_time(from, "%b %e, %H:%M"),
            local_time(until, "%b %e, %H:%M")
        );
    }
    if age > STALE_SECONDS {
        let title = "The drive watch has stopped".to_owned();
        let text = format!(
            "{title}.\nIt last reported {} ago, so nobody knows how the {name} drive is now. This \
             was its last report:\n\n{text}\n\n\
             This starts a check, and does nothing if one is running:\n\
             /bin/launchctl kickstart gui/{}/{LABEL}",
            span(age),
            unsafe { libc::getuid() }
        );
        return Report {
            title,
            text,
            now: String::new(),
            code: 2,
        };
    }
    let code = u8::from(status.state != State::Healthy);
    Report {
        title,
        text,
        now: now_text,
        code,
    }
}

fn report(options: &Options) -> Report {
    match Status::load(&options.state) {
        Some(status) => describe(&status, now()),
        None => Report {
            title: "The drive watch has not run yet".to_owned(),
            text: format!(
                "The drive watch has not run yet: there is no report in {}.",
                options.state.display()
            ),
            now: String::new(),
            code: 2,
        },
    }
}

fn print_status(options: &Options) -> ExitCode {
    let report = report(options);
    println!("{}{}", report.text, report.now);
    ExitCode::from(report.code)
}

/// Finder starts the app this way. The app is over at once, because a second
/// double click on one that is still open and answers no events only fails.
fn open_window(options: &Options) -> io::Result<ExitCode> {
    detach(options, &["window"])?;
    Ok(ExitCode::SUCCESS)
}

/// Starts this program again to show something, and does not wait for it.
///
/// In a process group of its own, because launchd ends a check's when the check
/// is over. With no output of the caller's, or whoever reads that would wait
/// until the dialog is closed.
fn detach(options: &Options, command: &[&str]) -> io::Result<()> {
    let errors = File::create(options.state.join("dialog.log")).map_or(Stdio::null(), Stdio::from);
    Command::new(env::current_exe()?)
        .args(command)
        .arg("--state")
        .arg(&options.state)
        .arg("--dialog")
        .arg(&options.dialog)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(errors)
        .process_group(0)
        .spawn()?;
    Ok(())
}

fn window(options: &Options) -> io::Result<ExitCode> {
    let until = Instant::now() + Duration::from_secs(DIALOG_SECONDS);
    while Instant::now() < until {
        let mut report = report(options);
        report.text += &report.now;
        let child = dialog(options, &report, &["Refresh", "Close"])?;
        let answer = wait(child, || Instant::now() < until)?;
        if answer.is_none_or(|answer| answer.stdout.trim_ascii() != b"Refresh") {
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Shows one announcement: `alert trouble SINCE` or `alert recovered SINCE`. It
/// closes by itself as soon as it is no longer true, or the watch has stopped
/// and nobody knows. If the same trouble turns into another kind, it says that
/// instead.
fn alert(options: &Options) -> io::Result<ExitCode> {
    let [kind, since] = options.words.as_slice() else {
        return Err(io::Error::other("alert needs a kind and a time"));
    };
    let current = || {
        Status::load(&options.state).filter(|status| {
            status.since.to_string() == *since
                && (status.state == State::Healthy) == (kind == "recovered")
                && now().abs_diff(status.checked) <= STALE_SECONDS
        })
    };
    let until = Instant::now() + Duration::from_secs(DIALOG_SECONDS);
    while Instant::now() < until
        && let Some(status) = current()
    {
        let child = dialog(options, &describe(&status, now()), &["OK"])?;
        let still = || current().is_some_and(|now| now.state == status.state);
        if wait(child, || Instant::now() < until && still())?.is_some() {
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Tells the next check that an announcement was not shown, and why: nobody
/// reads what a detached process prints.
fn report_failure(options: &Options, error: &io::Error) {
    let Some(since) = options.words.get(1) else {
        return;
    };
    // One line, and not a long one, because it goes to the log.
    let error: String = error.to_string().chars().take(300).collect();
    let new = options.state.join("alert-failed.new");
    let _ = fs::write(&new, format!("{since} {}", error.replace('\n', " ")))
        .and_then(|()| fs::rename(&new, options.state.join("alert-failed")));
}

fn take_failure(options: &Options) -> Option<(u64, String)> {
    let path = options.state.join("alert-failed");
    let text = fs::read_to_string(&path).ok()?;
    fs::remove_file(&path).ok()?;
    let (since, error) = text.split_once(' ')?;
    Some((since.parse().ok()?, error.to_owned()))
}

/// `display dialog` in a process of its own: the way this repository already
/// asks for a password (../askpass.nix). It needs no permission, where a
/// notification would first have to ask for one.
fn dialog(options: &Options, report: &Report, buttons: &[&str]) -> io::Result<Child> {
    let script = format!(
        "button returned of (display dialog (item 1 of argv) with title (item 2 of argv) \
         buttons {{\"{}\"}} default button \"{}\" with icon {} giving up after {DIALOG_SECONDS})",
        buttons.join("\", \""),
        buttons[buttons.len() - 1],
        if report.code == 0 { "note" } else { "caution" },
    );
    Command::new(&options.dialog)
        .args(["-e", "on run argv", "-e", &script, "-e", "end run"])
        .arg(&report.text)
        .arg(&report.title)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| io::Error::other(format!("{}: {error}", options.dialog.display())))
}

/// Waits for a dialog while `wanted`, then closes it.
fn wait(mut child: Child, wanted: impl Fn() -> bool) -> io::Result<Option<Output>> {
    while child.try_wait()?.is_none() {
        if !wanted() {
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(500));
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!(
            "{}, {}",
            output.status,
            error.trim()
        )));
    }
    Ok(Some(output))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn span(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

fn local_time(seconds: u64, format: &str) -> String {
    let format = CString::new(format).expect("a format without NUL");
    let mut text = [0u8; 64];
    let length = unsafe {
        let mut parts: libc::tm = std::mem::zeroed();
        libc::localtime_r(&(seconds as c_long), &mut parts);
        libc::strftime(
            text.as_mut_ptr().cast(),
            text.len(),
            format.as_ptr(),
            &parts,
        )
    };
    String::from_utf8_lossy(&text[..length]).into_owned()
}
