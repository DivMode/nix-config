mod planner;

use planner::{desired_slot, owned_name, positive_integer, Action, GuestSlot, Kind, Registration};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::env;
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_secs(5);
const BACKOFF: Duration = Duration::from_secs(60);
const LIST_INTERVAL: Duration = Duration::from_secs(300);
const CHECK_TIMEOUT: Duration = Duration::from_secs(300);
const SLOT_HELPER: &str = "/usr/local/sbin/ci-runner-slot";

type Result<T> = std::result::Result<T, String>;

fn output(command: &mut Command, operation: &str) -> Result<Vec<u8>> {
    let result = command
        .output()
        .map_err(|error| format!("{operation}: {error}"))?;
    if !result.status.success() {
        return Err(format!("{operation} failed ({})", result.status));
    }
    Ok(result.stdout)
}

fn list_output_before(command: &mut Command, deadline: Instant) -> Result<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("gh list runners: {error}"))?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    // Drain the pipe while waiting so pagination cannot block gh on a full pipe.
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            // The Child is the gh process spawned above and has not been reaped.
            let _ = child.kill();
            let _ = child.wait();
            return Err("gh list runners exceeded the check deadline".to_owned());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return reader
                    .join()
                    .map_err(|_| "could not collect gh list output".to_owned())?
                    .map_err(|error| format!("read gh list output: {error}"));
            }
            Ok(Some(status)) => return Err(format!("gh list runners failed ({status})")),
            Ok(None) => sleep(remaining.min(Duration::from_millis(100))),
            Err(error) => return Err(format!("wait for gh list runners: {error}")),
        }
    }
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
        let mut command = self.api("");
        command.args(["--paginate", "--slurp"]);
        let bytes = match deadline {
            Some(deadline) => list_output_before(&mut command, deadline),
            None => output(&mut command, "gh list runners"),
        }?;
        let pages: Vec<RunnerPage> = serde_json::from_slice(&bytes)
            .map_err(|error| format!("invalid gh list response: {error}"))?;
        Ok(pages.into_iter().flat_map(|page| page.runners).collect())
    }

    fn owned<'a>(&self, runner: &'a ListedRunner) -> Option<Registration<'a>> {
        let (slot, kind) = owned_name(&self.name, &runner.name)?;
        Some(Registration {
            id: runner.id,
            slot,
            kind,
            busy: runner.busy,
        })
    }

    fn generate(&self, name: &str, labels: &[String]) -> Result<JitConfig> {
        let mut command = self.api("/generate-jitconfig");
        command
            .args([
                "--method",
                "POST",
                "-F",
                "runner_group_id=1",
                "-f",
                "work_folder=_work",
            ])
            .arg("-f")
            .arg(format!("name={name}"));
        for label in labels {
            command.arg("-f").arg(format!("labels[]={label}"));
        }
        let bytes = output(&mut command, "gh generate JIT config")?;
        // Never include output or parse diagnostics from a credential response.
        serde_json::from_slice(&bytes).map_err(|_| "invalid gh JIT config response".to_owned())
    }

    fn delete(&self, id: u64) -> Result<()> {
        output(
            self.api(&format!("/{id}"))
                .args(["--method", "DELETE", "--silent"]),
            "gh delete runner",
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
        )?;
        Ok(String::from_utf8_lossy(&stamp).trim_end() == self.stamp)
    }

    fn status(&self, count: usize) -> Result<BTreeMap<String, GuestSlot>> {
        let bytes = output(
            self.command()
                .args([SLOT_HELPER, "status", &count.to_string()]),
            "orb read slot status",
        )?;
        let status = String::from_utf8(bytes).map_err(|_| "slot status is not UTF-8".to_owned())?;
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
                    running: matches!(*state, "active" | "activating"),
                    present: *presence == "present",
                },
            );
        }
        if !(1..=count).all(|slot| slots.contains_key(&slot.to_string())) {
            return Err("guest status omitted a desired slot".to_owned());
        }
        Ok(slots)
    }

    fn slot_command(&self, args: &[&str]) -> Result<Command> {
        if !self.ready()? {
            return Err("guest stopped or provisioning stamp changed".to_owned());
        }
        let mut command = self.command();
        command.arg(SLOT_HELPER).args(args);
        Ok(command)
    }

    fn start(&self, slot: &str, encoded: &str) -> Result<()> {
        let mut child = self
            .slot_command(&["start", slot])?
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("orb start slot {slot}: {error}"))?;
        let sent = child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(encoded.as_bytes());
        let status = child
            .wait()
            .map_err(|error| format!("orb start slot {slot}: {error}"))?;
        sent.map_err(|error| format!("send JIT config to slot {slot}: {error}"))?;
        if !status.success() {
            return Err(format!("orb start slot {slot} failed ({status})"));
        }
        Ok(())
    }
}

struct Supervisor {
    github: GitHub,
    guest: Guest,
    count: usize,
    labels: Vec<String>,
}

impl Supervisor {
    fn start(&self, slot: &str) -> Result<()> {
        let mut nonce = [0; 4];
        File::open("/dev/urandom")
            .and_then(|mut random| random.read_exact(&mut nonce))
            .map_err(|error| format!("read random runner suffix: {error}"))?;
        let nonce = u32::from_be_bytes(nonce);
        let name = format!("{}-{slot}-jit{nonce:08x}", self.github.name);
        println!("starting slot {slot} as {name}");
        let jit = self.github.generate(&name, &self.labels)?;
        if let Err(start_error) = self.guest.start(slot, &jit.encoded_jit_config) {
            let id = jit.runner.id;
            println!("deleting runner {id} after start failed for slot {slot}");
            return match self.github.delete(id) {
                Ok(()) => Err(start_error),
                Err(delete_error) => Err(format!(
                    "{start_error}; runner {id} cleanup: {delete_error}"
                )),
            };
        }
        Ok(())
    }

    fn reconcile(&self, last_list: &mut Option<Instant>) -> Result<()> {
        if !self.guest.ready()? {
            return Ok(());
        }
        let slots = self.guest.status(self.count)?;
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
            .filter_map(|runner| self.github.owned(runner))
            .collect();

        for action in planner::plan(self.count, &registrations, &slots) {
            match action {
                Action::Stop(slot) => {
                    println!("stopping slot {slot}");
                    output(
                        &mut self.guest.slot_command(&["stop", slot])?,
                        "orb stop slot",
                    )?;
                }
                Action::Delete(id) => {
                    println!("deleting runner {id}");
                    self.github.delete(id)?;
                }
                Action::Start(slot) => self.start(&slot.to_string())?,
                Action::RemoveDir(slot) => {
                    println!("removing surplus slot {slot}");
                    output(
                        &mut self
                            .guest
                            .slot_command(&["remove", slot, &self.count.to_string()])?,
                        "orb remove surplus slot",
                    )?;
                }
            }
        }
        Ok(())
    }

    fn run(&self) -> ! {
        let mut last_list = None;
        loop {
            let delay = match self.reconcile(&mut last_list) {
                Ok(()) => POLL,
                Err(error) => {
                    eprintln!("{}: {error}; retrying in 60 seconds", self.guest.instance);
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
                let current = listed
                    .iter()
                    .filter(|runner| {
                        (runner.status == "online" || runner.busy)
                            && github
                                .owned(runner)
                                .is_some_and(|entry| entry.kind == Kind::Jit)
                    })
                    .count();
                if current >= count {
                    println!(
                        "{}: {current}/{count} JIT runners online or busy",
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
        "{}: timed out after 5 minutes waiting for {count} JIT runners online or busy (last count: {last_count})",
        github.name
    ))
}

fn main_result() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next();
    let run = match mode.as_deref() {
        Some("run") => true,
        Some("check") => false,
        _ => return Err("expected subcommand run or check".to_owned()),
    };
    let mut options = BTreeMap::new();
    let mut labels = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--gh" | "--repository" | "--name" | "--runners" => {}
            "--instance" | "--orb" | "--label" | "--provision-stamp" if run => {}
            _ => return Err(format!("unexpected argument {arg}")),
        }
        let value = args
            .next()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{arg} requires a value"))?;
        if arg == "--label" {
            labels.push(value);
        } else if options.insert(arg.clone(), value).is_some() {
            return Err(format!("{arg} was supplied more than once"));
        }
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
    Supervisor {
        github,
        guest: Guest {
            orb: PathBuf::from(take("--orb")?),
            instance: take("--instance")?,
            stamp: take("--provision-stamp")?,
        },
        count: total,
        labels,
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
