mod planner;

use planner::{desired_slot, owned_name, positive_integer, Action, GuestSlot, Registration};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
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
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
const SLOT_HELPER: &str = "/usr/local/sbin/ci-runner-slot";

type Result<T> = std::result::Result<T, String>;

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

    fn owned<'a>(&self, runner: &'a ListedRunner) -> Option<Registration<'a>> {
        Some(Registration {
            id: runner.id,
            slot: owned_name(&self.name, &runner.name)?,
            busy: runner.busy,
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
            },
        );
    }
    if !(1..=count).all(|slot| slots.contains_key(&slot.to_string())) {
        return Err("guest status omitted a desired slot".to_owned());
    }
    Ok(slots)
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
        // OrbStack can fail to acknowledge a start the guest already accepted.
        self.guest
            .start(slot, jit.encoded_jit_config)
            .map_err(|error| {
                format!(
                    "{error}; leaving runner {} for the next reconciliation",
                    jit.runner.id
                )
            })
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

        // One failed action (GitHub refusing to delete a runner that took a
        // job after the listing, say) must not hold up the other slots: log
        // it, carry on, and let the next pass decide again. Any failure still
        // backs the loop off, so a slot that cannot start is not retried (and
        // registered again) every few seconds.
        let mut failed = 0;
        for action in planner::plan(self.count, &registrations, &slots) {
            let result = match action {
                Action::Stop(slot) => {
                    println!("stopping slot {slot}");
                    self.guest
                        .slot_command(&["stop", slot])
                        .and_then(|mut command| {
                            output(&mut command, "orb stop slot", None, None).map(drop)
                        })
                }
                Action::Delete(id) => {
                    println!("deleting runner {id}");
                    self.github.delete(id)
                }
                Action::Start(slot) => self.start(&slot.to_string()),
                Action::RemoveDir(slot) => {
                    println!("removing surplus slot {slot}");
                    self.guest
                        .slot_command(&["remove", slot, &self.count.to_string()])
                        .and_then(|mut command| {
                            output(&mut command, "orb remove surplus slot", None, None).map(drop)
                        })
                }
            };
            if let Err(error) = result {
                eprintln!("{}: {error}", self.guest.instance);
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

#[cfg(test)]
mod tests {
    use super::*;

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
        })
        .collect::<Vec<_>>();
        assert_eq!(github.ready_slots(&listed, 2), 1);
        assert_eq!(github.ready_slots(&listed, 4), 3);
    }
}
