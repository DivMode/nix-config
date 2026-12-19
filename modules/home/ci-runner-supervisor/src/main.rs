mod mac;
mod planner;

use planner::{desired_slot, owned_name, positive_integer, Action, GuestSlot, Registration};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const POLL: Duration = Duration::from_secs(5);
const BACKOFF: Duration = Duration::from_secs(60);
const LIST_INTERVAL: Duration = Duration::from_secs(300);
const CHECK_TIMEOUT: Duration = Duration::from_secs(300);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
const SLOT_HELPER: &str = "/usr/local/sbin/ci-runner-slot";

type Result<T> = std::result::Result<T, String>;

/// The file `run --log` names.
static LOG: OnceLock<PathBuf> = OnceLock::new();

macro_rules! log {
    ($($arg:tt)*) => {
        write_log(&format!($($arg)*))
    };
}

/// Appends one line, prefixed with the UTC time (launchd adds none), to the
/// `--log` file. The file is opened for each line: newsyslog renames it to
/// rotate it, and a file kept open would follow the rename, so a supervisor
/// that never restarts would grow the rotated copy without bound. Without
/// `--log`, or when the file cannot be written, the line goes to stderr.
fn write_log(message: &str) {
    let line = format!("{} {message}\n", utc(SystemTime::now()));
    let written = LOG.get().is_some_and(|path| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(line.as_bytes()))
            .is_ok()
    });
    if !written {
        eprint!("{line}");
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ`, by Howard Hinnant's days-to-civil algorithm, so
/// the supervisor needs no date crate.
fn utc(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, second) = (seconds / 86_400, seconds % 86_400);
    let shifted = days + 719_468;
    let (era, day_of_era) = (shifted / 146_097, shifted % 146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second / 3_600,
        second % 3_600 / 60,
        second % 60
    )
}

fn output(
    command: &mut Command,
    operation: &str,
    input: Option<String>,
    deadline: Option<Instant>,
) -> Result<Vec<u8>> {
    let command_deadline = Instant::now() + COMMAND_TIMEOUT;
    let deadline = deadline.map_or(command_deadline, |deadline| deadline.min(command_deadline));
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{operation}: {error}"))?;
    // A guest that stops reading stdin must not stall the deadline.
    let writer = input.map(|input| {
        let mut stdin = child.stdin.take().expect("piped stdin");
        std::thread::spawn(move || stdin.write_all(input.as_bytes()))
    });
    let mut stdout = child.stdout.take().expect("piped stdout");
    // Drain the pipe while waiting so pagination cannot block gh on a full pipe.
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    loop {
        let status = match child.try_wait() {
            Ok(status) => status,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("wait for {operation}: {error}"));
            }
        };
        if let Some(status) = status {
            if !status.success() {
                return Err(format!("{operation} failed ({status})"));
            }
            if reader.is_finished() && writer.as_ref().is_none_or(|writer| writer.is_finished()) {
                break;
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            if status.is_none() {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(format!("{operation} exceeded its deadline"));
        }
        sleep(remaining.min(Duration::from_millis(100)));
    }
    if let Some(writer) = writer {
        writer
            .join()
            .map_err(|_| format!("could not send {operation} input"))?
            .map_err(|error| format!("write {operation} input: {error}"))?;
    }
    reader
        .join()
        .map_err(|_| format!("could not collect {operation} output"))?
        .map_err(|error| format!("read {operation} output: {error}"))
}

struct GitHub {
    gh: PathBuf,
    repository: String,
    name: String,
}

#[derive(Deserialize)]
struct RunnerPage {
    runners: Vec<ListedRunner>,
}

#[derive(Deserialize)]
struct ListedRunner {
    id: u64,
    name: String,
    status: String,
    busy: bool,
    labels: Vec<ListedLabel>,
}

#[derive(Deserialize)]
struct ListedLabel {
    name: String,
}

#[derive(Deserialize)]
struct CreatedRunner {
    id: u64,
}

#[derive(Deserialize)]
struct JitConfig {
    runner: CreatedRunner,
    encoded_jit_config: String,
}

impl GitHub {
    fn api(&self, suffix: &str) -> Command {
        let mut command = Command::new(&self.gh);
        command.args(["api", "--hostname", "github.com"]);
        command.arg(format!("repos/{}/actions/runners{suffix}", self.repository));
        command
    }

    fn list(&self, deadline: Option<Instant>) -> Result<Vec<ListedRunner>> {
        // The API's maximum page size: one page for any realistic repository,
        // so a runner removed mid-listing cannot shift another off the pages
        // read, which would hide a busy registration from the planner.
        let mut command = self.api("?per_page=100");
        command.args(["--paginate", "--slurp"]);
        let bytes = output(&mut command, "gh list runners", None, deadline)?;
        let pages: Vec<RunnerPage> = serde_json::from_slice(&bytes)
            .map_err(|error| format!("invalid gh list response: {error}"))?;
        Ok(pages.into_iter().flat_map(|page| page.runners).collect())
    }

    fn owned<'a>(
        &self,
        runner: &'a ListedRunner,
        desired: impl Fn(&str) -> Vec<String>,
    ) -> Option<Registration<'a>> {
        let slot = owned_name(&self.name, &runner.name)?;
        // GitHub matches and deduplicates labels without regard to case.
        let set = |names: &mut dyn Iterator<Item = &str>| -> BTreeSet<String> {
            names.map(str::to_ascii_lowercase).collect()
        };
        let listed = set(&mut runner.labels.iter().map(|label| label.name.as_str()));
        let wanted = set(&mut desired(slot).iter().map(String::as_str));
        Some(Registration {
            id: runner.id,
            slot,
            busy: runner.busy,
            labels_match: listed == wanted,
        })
    }

    fn ready_slots(&self, listed: &[ListedRunner], count: usize) -> usize {
        listed
            .iter()
            .filter(|runner| runner.status == "online" || runner.busy)
            .filter_map(|runner| owned_name(&self.name, &runner.name))
            .filter(|slot| desired_slot(slot, count))
            .collect::<BTreeSet<_>>()
            .len()
    }

    fn generate(&self, name: &str, labels: &[String], work_folder: &str) -> Result<JitConfig> {
        let mut command = self.api("/generate-jitconfig");
        command
            .args(["--method", "POST", "-F", "runner_group_id=1"])
            .arg("-f")
            .arg(format!("work_folder={work_folder}"))
            .arg("-f")
            .arg(format!("name={name}"));
        for label in labels {
            command.arg("-f").arg(format!("labels[]={label}"));
        }
        let bytes = output(&mut command, "gh generate JIT config", None, None)?;
        // Never include output or parse diagnostics from a credential response.
        serde_json::from_slice(&bytes).map_err(|_| "invalid gh JIT config response".to_owned())
    }

    fn delete(&self, id: u64) -> Result<()> {
        output(
            self.api(&format!("/{id}"))
                .args(["--method", "DELETE", "--silent"]),
            "gh delete runner",
            None,
            None,
        )?;
        Ok(())
    }
}

struct Guest {
    orb: PathBuf,
    instance: String,
    stamp: String,
}

impl Guest {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.orb);
        command.args(["-m", &self.instance, "-u", "root", "-w", "/"]);
        command
    }

    fn ready(&self) -> Result<bool> {
        // A guest command can boot a stopped VM. Leave startup to its agent.
        let running = output(
            Command::new(&self.orb).args(["list", "--running", "--quiet"]),
            "orb list running VMs",
            None,
            None,
        )?;
        if !String::from_utf8_lossy(&running)
            .lines()
            .any(|name| name == self.instance)
        {
            return Ok(false);
        }
        let stamp = output(
            self.command().args(["cat", "/run/ci-runner-provisioned"]),
            "orb read provisioning stamp",
            None,
            None,
        )?;
        Ok(String::from_utf8_lossy(&stamp).trim_end() == self.stamp)
    }

    fn status(&self, count: usize) -> Result<BTreeMap<String, GuestSlot>> {
        let bytes = output(
            self.command()
                .args([SLOT_HELPER, "status", &count.to_string()]),
            "orb read slot status",
            None,
            None,
        )?;
        parse_slot_status(&bytes, count)
    }

    fn slot_command(&self, args: &[&str]) -> Result<Command> {
        if !self.ready()? {
            return Err("guest stopped or provisioning stamp changed".to_owned());
        }
        let mut command = self.command();
        command.arg(SLOT_HELPER).args(args);
        Ok(command)
    }

    fn start(&self, slot: &str, encoded: String) -> Result<()> {
        output(
            &mut self.slot_command(&["start", slot])?,
            &format!("orb start slot {slot}"),
            Some(encoded),
            None,
        )?;
        Ok(())
    }

    fn stop(&self, slot: &str) -> Result<()> {
        output(
            &mut self.slot_command(&["stop", slot])?,
            "orb stop slot",
            None,
            None,
        )
        .map(drop)
    }

    fn remove(&self, slot: &str, count: usize) -> Result<()> {
        output(
            &mut self.slot_command(&["remove", slot, &count.to_string()])?,
            "orb remove surplus slot",
            None,
            None,
        )
        .map(drop)
    }
}

fn parse_slot_status(bytes: &[u8], count: usize) -> Result<BTreeMap<String, GuestSlot>> {
    let status = std::str::from_utf8(bytes).map_err(|_| "slot status is not UTF-8".to_owned())?;
    let mut slots = BTreeMap::new();
    for line in status.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [slot, state, presence @ ("present" | "absent")] = fields.as_slice() else {
            return Err("invalid slot status line".to_owned());
        };
        if !positive_integer(slot) || slots.contains_key(*slot) {
            return Err("invalid or repeated slot number in guest status".to_owned());
        }
        slots.insert(
            (*slot).to_owned(),
            GuestSlot {
                running: matches!(*state, "active" | "activating" | "deactivating"),
                present: *presence == "present",
                stale: false,
            },
        );
    }
    if !(1..=count).all(|slot| slots.contains_key(&slot.to_string())) {
        return Err("guest status omitted a desired slot".to_owned());
    }
    Ok(slots)
}

enum Backend {
    Orb(Guest),
    Mac(mac::Slots),
}

impl Backend {
    fn instance(&self) -> &str {
        match self {
            Self::Orb(guest) => &guest.instance,
            Self::Mac(_) => "mac",
        }
    }

    fn log_action(&self, message: std::fmt::Arguments<'_>) {
        match self {
            Self::Orb(_) => log!("{message}"),
            Self::Mac(_) => log!("{}: {message}", self.instance()),
        }
    }

    fn ready(&self) -> Result<bool> {
        match self {
            Self::Orb(guest) => guest.ready(),
            Self::Mac(slots) => slots.ready(),
        }
    }

    fn status(&self, count: usize) -> Result<BTreeMap<String, GuestSlot>> {
        match self {
            Self::Orb(guest) => guest.status(count),
            Self::Mac(slots) => slots.status(),
        }
    }

    fn start(&self, slot: &str, encoded: String) -> Result<()> {
        match self {
            Self::Orb(guest) => guest.start(slot, encoded),
            Self::Mac(slots) => slots.start(slot, &encoded),
        }
    }

    fn work_folder(&self, slot: &str) -> String {
        match self {
            Self::Orb(_) => "_work".to_owned(),
            Self::Mac(slots) => slots.work_folder(slot),
        }
    }

    fn stop(&self, slot: &str) -> Result<()> {
        match self {
            Self::Orb(guest) => guest.stop(slot),
            Self::Mac(slots) => slots.stop(slot),
        }
    }

    fn remove(&self, slot: &str, count: usize) -> Result<()> {
        match self {
            Self::Orb(guest) => guest.remove(slot, count),
            Self::Mac(_) => Ok(()),
        }
    }
}

fn random_nonce() -> std::io::Result<u32> {
    let mut bytes = [0; 4];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(u32::from_be_bytes(bytes))
}

struct Supervisor {
    github: GitHub,
    backend: Backend,
    count: usize,
    labels: Vec<String>,
    /// Extra labels by slot number, on top of `labels`.
    slot_labels: BTreeMap<String, Vec<String>>,
}

impl Supervisor {
    fn slot_labels(&self, slot: &str) -> Vec<String> {
        let extra = self.slot_labels.get(slot).into_iter().flatten();
        self.labels.iter().chain(extra).cloned().collect()
    }

    fn start(&self, slot: &str) -> Result<()> {
        let nonce =
            random_nonce().map_err(|error| format!("read random runner suffix: {error}"))?;
        let name = format!("{}-{slot}-jit{nonce:08x}", self.github.name);
        self.backend
            .log_action(format_args!("starting slot {slot} as {name}"));
        let jit = self.github.generate(
            &name,
            &self.slot_labels(slot),
            &self.backend.work_folder(slot),
        )?;
        // A failed start can leave a registration for the next listing.
        self.backend
            .start(slot, jit.encoded_jit_config)
            .map_err(|error| {
                format!(
                    "{error}; leaving runner {} for the next reconciliation",
                    jit.runner.id
                )
            })
    }

    fn reconcile(&self, last_list: &mut Option<Instant>) -> Result<()> {
        if !self.backend.ready()? {
            return Ok(());
        }
        let slots = self.backend.status(self.count)?;
        let needs_list = slots.iter().any(|(slot, state)| {
            if desired_slot(slot, self.count) {
                !state.running
            } else {
                state.present
            }
        });
        if !needs_list && last_list.is_some_and(|time| time.elapsed() < LIST_INTERVAL) {
            return Ok(());
        }
        let listed = self.github.list(None)?;
        *last_list = Some(Instant::now());
        let registrations: Vec<_> = listed
            .iter()
            .filter_map(|runner| self.github.owned(runner, |slot| self.slot_labels(slot)))
            .collect();

        // One failed action (GitHub refusing to delete a runner that took a
        // job after the listing, say) must not hold up the other slots: log
        // it, carry on, and let the next pass decide again. Any failure still
        // backs the loop off, so a slot that cannot start is not retried (and
        // registered again) every few seconds.
        let mut failed = 0;
        let instance = self.backend.instance();
        for action in planner::plan(self.count, &registrations, &slots) {
            let result = match action {
                Action::Stop(slot) => {
                    self.backend
                        .log_action(format_args!("stopping slot {slot}"));
                    self.backend.stop(slot)
                }
                Action::Delete(id) => {
                    self.backend
                        .log_action(format_args!("deleting runner {id}"));
                    let deleted = self.github.delete(id);
                    if deleted.is_ok() {
                        // A listener can outlive its deleted registration
                        // (actions/runner#4617): list again on the next pass
                        // so the planner stops and refills its slot then,
                        // not after LIST_INTERVAL.
                        *last_list = None;
                    }
                    deleted
                }
                Action::Start(slot) => self.start(&slot.to_string()),
                Action::RemoveDir(slot) => {
                    self.backend
                        .log_action(format_args!("removing surplus slot {slot}"));
                    self.backend.remove(slot, self.count)
                }
            };
            if let Err(error) = result {
                log!("{instance}: {error}");
                failed += 1;
            }
        }
        if failed > 0 {
            return Err(format!("{failed} action(s) failed"));
        }
        Ok(())
    }

    fn run(&self) -> ! {
        let mut last_list = None;
        loop {
            let delay = match self.reconcile(&mut last_list) {
                Ok(()) => POLL,
                Err(error) => {
                    log!(
                        "{}: {error}; retrying in 60 seconds",
                        self.backend.instance()
                    );
                    BACKOFF
                }
            };
            sleep(delay);
        }
    }
}

fn check(github: &GitHub, count: usize) -> Result<()> {
    let deadline = Instant::now() + CHECK_TIMEOUT;
    let mut online = None;
    while Instant::now() < deadline {
        let delay = match github.list(Some(deadline)) {
            Ok(listed) => {
                let current = github.ready_slots(&listed, count);
                if current >= count {
                    println!(
                        "{}: {current}/{count} declared slots have a JIT runner online or busy",
                        github.name
                    );
                    return Ok(());
                }
                online = Some(current);
                POLL
            }
            Err(error) => {
                eprintln!("{}: {error}; retrying in up to 60 seconds", github.name);
                BACKOFF
            }
        };
        sleep(delay.min(deadline.saturating_duration_since(Instant::now())));
    }
    let last_count = online.map_or("unavailable".to_owned(), |online| online.to_string());
    Err(format!(
        "{}: timed out after 5 minutes waiting for all {count} declared slots to have a JIT runner online or busy (last count: {last_count})",
        github.name
    ))
}

/// `--slot-label <slot>=<label>` values: extra labels for one declared slot.
fn parse_slot_labels(
    values: &[String],
    base: &[String],
    count: usize,
) -> Result<BTreeMap<String, Vec<String>>> {
    let mut slots = BTreeMap::<String, Vec<String>>::new();
    for value in values {
        let (slot, label) = value
            .split_once('=')
            .filter(|(slot, label)| {
                desired_slot(slot, count)
                    && positive_integer(slot)
                    && !label.is_empty()
                    && label.trim() == *label
            })
            .ok_or_else(|| {
                format!(
                    "--slot-label {value}: expected <slot>=<label> for a slot from 1 to {count}"
                )
            })?;
        let extra = slots.entry(slot.to_owned()).or_default();
        if base
            .iter()
            .chain(extra.iter())
            .any(|known| known.eq_ignore_ascii_case(label))
        {
            return Err(format!(
                "--slot-label {value}: slot {slot} already has label {label}"
            ));
        }
        extra.push(label.to_owned());
    }
    Ok(slots)
}

fn main_result() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next();
    let run = match mode.as_deref() {
        Some("run") => true,
        Some("check") => false,
        Some("slot") => return mac::run_slot(args),
        _ => return Err("expected subcommand run, check or slot".to_owned()),
    };
    let mut options = BTreeMap::new();
    let mut labels = Vec::new();
    let mut slot_labels = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--gh" | "--repository" | "--name" | "--runners" => {}
            "--instance" | "--orb" | "--label" | "--slot-label" | "--provision-stamp" | "--log"
            | "--slots-dir" | "--capacity" | "--work-root" | "--slot-launcher"
                if run => {}
            _ => return Err(format!("unexpected argument {arg}")),
        }
        let value = args
            .next()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{arg} requires a value"))?;
        if arg == "--label" {
            labels.push(value);
        } else if arg == "--slot-label" {
            slot_labels.push(value);
        } else if options.insert(arg.clone(), value).is_some() {
            return Err(format!("{arg} was supplied more than once"));
        }
    }
    let log = options.remove("--log");
    let mac_backend = [
        "--slots-dir",
        "--capacity",
        "--work-root",
        "--slot-launcher",
    ]
    .iter()
    .any(|arg| options.contains_key(*arg));
    if mac_backend
        && ["--instance", "--orb", "--provision-stamp"]
            .iter()
            .any(|arg| options.contains_key(*arg))
    {
        return Err("cannot combine Mac and OrbStack backend arguments".to_owned());
    }
    let mut take = |arg| options.remove(arg).ok_or_else(|| format!("missing {arg}"));
    let github = GitHub {
        gh: PathBuf::from(take("--gh")?),
        repository: take("--repository")?,
        name: take("--name")?,
    };
    let count = take("--runners")?;
    let total = count
        .parse::<usize>()
        .ok()
        .filter(|_| positive_integer(&count))
        .ok_or_else(|| "--runners must be a positive integer".to_owned())?;
    if !run {
        return check(&github, total);
    }
    let slot_labels = parse_slot_labels(&slot_labels, &labels, total)?;
    if let Some(log) = log {
        LOG.get_or_init(|| PathBuf::from(log));
    }
    let backend = if mac_backend {
        let dir = PathBuf::from(take("--slots-dir")?);
        let capacity = take("--capacity")?;
        let capacity = capacity
            .parse::<usize>()
            .ok()
            .filter(|_| positive_integer(&capacity))
            .filter(|capacity| *capacity >= total)
            .ok_or_else(|| {
                "--capacity must be an integer at least as large as --runners".to_owned()
            })?;
        Backend::Mac(mac::Slots::new(
            dir,
            capacity,
            PathBuf::from(take("--work-root")?),
            options.remove("--slot-launcher").map(PathBuf::from),
        ))
    } else {
        Backend::Orb(Guest {
            orb: PathBuf::from(take("--orb")?),
            instance: take("--instance")?,
            stamp: take("--provision-stamp")?,
        })
    };
    Supervisor {
        github,
        backend,
        count: total,
        labels,
        slot_labels,
    }
    .run()
}

fn main() -> ExitCode {
    match main_result() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ci-runner-supervisor: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_time_is_utc_across_leap_days() {
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_709_164_800, "2024-02-29T00:00:00Z"),
            (1_796_342_399, "2026-12-03T23:59:59Z"),
        ] {
            assert_eq!(utc(UNIX_EPOCH + Duration::from_secs(seconds)), expected);
        }
    }

    #[test]
    fn slot_labels_add_to_the_base_labels_of_declared_slots_only() {
        let base = ["self-hosted".to_owned(), "macOS".to_owned()];
        let parsed = parse_slot_labels(
            &[
                "1=heavy".to_owned(),
                "2=heavy".to_owned(),
                "2=extra".to_owned(),
            ],
            &base,
            2,
        )
        .unwrap();
        assert_eq!(parsed["1"], ["heavy"]);
        assert_eq!(parsed["2"], ["heavy", "extra"]);
        for bad in [
            "3=heavy", "0=heavy", "01=heavy", "1=", "heavy", "1=macOS", "1=MACOS", "1= heavy",
        ] {
            assert!(
                parse_slot_labels(&[bad.to_owned()], &base, 2).is_err(),
                "{bad}"
            );
        }
        assert!(parse_slot_labels(&["1=a".to_owned(), "1=A".to_owned()], &base, 2).is_err());
    }

    // GitHub compares labels without regard to case, so only a different set
    // of names, not different casing, means the registration drifted.
    #[test]
    fn listed_labels_must_equal_the_slot_labels() {
        let github = GitHub {
            gh: PathBuf::new(),
            repository: "owner/repo".to_owned(),
            name: "mac".to_owned(),
        };
        // The shape `gh api repos/{repo}/actions/runners` returns.
        let page: RunnerPage = serde_json::from_str(
            r#"{"total_count":2,"runners":[
              {"id":1,"name":"mac-1-jitabcdef01","os":"macOS","status":"online","busy":false,
               "labels":[{"id":1,"name":"self-hosted","type":"read-only"},{"id":2,"name":"macos","type":"read-only"},{"id":3,"name":"Heavy","type":"custom"}]},
              {"id":2,"name":"mac-2-jitabcdef02","os":"macOS","status":"online","busy":false,
               "labels":[{"id":1,"name":"self-hosted","type":"read-only"},{"id":2,"name":"macOS","type":"read-only"}]}
            ]}"#,
        )
        .unwrap();
        let desired = |_: &str| {
            vec![
                "macOS".to_owned(),
                "self-hosted".to_owned(),
                "heavy".to_owned(),
            ]
        };
        let matches: Vec<_> = page
            .runners
            .iter()
            .map(|runner| github.owned(runner, desired).unwrap().labels_match)
            .collect();
        assert_eq!(matches, [true, false]);
    }

    #[test]
    fn deactivating_slot_is_not_refilled_until_inactive() {
        let deactivating = parse_slot_status(b"1 deactivating present\n", 1).unwrap();
        assert!(!planner::plan(1, &[], &deactivating).contains(&Action::Start(1)));
        let inactive = parse_slot_status(b"1 inactive present\n", 1).unwrap();
        assert_eq!(planner::plan(1, &[], &inactive), [Action::Start(1)]);
    }

    #[test]
    fn check_counts_each_ready_desired_slot_once() {
        let github = GitHub {
            gh: PathBuf::new(),
            repository: "owner/repo".to_owned(),
            name: "orb-x".to_owned(),
        };
        let listed = [
            ("orb-x-1-jitabcdef01", "online", false),
            ("orb-x-1-jitabcdef02", "offline", true),
            ("orb-x-2-jitabcdef03", "offline", false),
            ("orb-x-3-jitabcdef04", "online", false),
            ("orb-x-4-jitabcdef05", "offline", true),
            ("orb-x-y-2-jitabcdef06", "online", false),
        ]
        .into_iter()
        .enumerate()
        .map(|(id, (name, status, busy))| ListedRunner {
            id: id as u64,
            name: name.to_owned(),
            status: status.to_owned(),
            busy,
            labels: Vec::new(),
        })
        .collect::<Vec<_>>();
        assert_eq!(github.ready_slots(&listed, 2), 1);
        assert_eq!(github.ready_slots(&listed, 4), 3);
    }
}
