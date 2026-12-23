//! What setup is doing, worked out from its log. The window's page
//! (bin/setup-window/page.html) puts it into words, and comes from main while
//! this program changes only with a new package. Raise the number in the page's
//! `setup-view` when the message of `Progress::view` changes its meaning.

use crate::nix::{plain, Nix, Running};
use crate::text::{capital, tidy};
use serde_json::{json, Value};
use std::collections::VecDeque;

/// The `@setup` marker a script prints as each step begins. The scripts run
/// them in this order, and the final rebuild repeats some. Those up to "build"
/// can run before anybody has an account.
const STEPS: [&str; 12] = [
    "preparing",
    "tools",
    "clone",
    "nix",
    "enrollment",
    "secrets",
    "build",
    "network",
    "system",
    "apps",
    "settings",
    "final",
];

fn index(marker: &str) -> Option<usize> {
    STEPS.iter().position(|step| *step == marker)
}

/// Lines kept for each step. The complete text stays in the setup log.
pub const LINES: usize = 5000;
/// Running jobs sent at a time.
const JOBS: usize = 4;
/// Without news for this long, setup may be stuck, or building something large:
/// kache printed nothing for over 10 minutes (travel Mac, 2026-12-22, from its
/// window). So the window then says so, and never opens the Mac by itself.
const STUCK: u64 = 5 * 60;
/// Failures in a row at one step that show a retry won't help.
const HOPELESS: u64 = 3;

/// Only the private root state can finish or fail an attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Running,
    /// Seconds until launchd starts the next attempt.
    Failed(u64),
    Done,
}

#[derive(Default)]
pub struct Progress {
    /// The person took the Mac before it was ready.
    pub taken: bool,
    /// When the current attempt began.
    began: u64,
    /// When the current attempt stopped, for any reason.
    ended: Option<u64>,
    /// The log says that the current attempt failed.
    broke: bool,
    /// Setup did all it can until somebody logs in.
    paused: bool,
    tries: u64,
    active: u64,
    step: usize,
    rows: [Row; STEPS.len()],
    waiting: bool,
    problem: Option<String>,
    warning: Option<String>,
    command: Option<String>,
    failure: Option<Failure>,
    /// How far the redrawn line was.
    reached: String,
    nix: Nix,
    brew: Option<Brew>,
}

/// The last failure, until an attempt gets past its step.
struct Failure {
    step: usize,
    times: u64,
    /// What setup said about it, and the command that ended it.
    problem: Option<String>,
    command: Option<String>,
}

#[derive(Default)]
struct Row {
    /// Kept across attempts, so a retry does not erase why the last one failed.
    lines: Lines,
    /// Seconds in earlier attempts.
    before: u64,
    began: Option<u64>,
    took: Option<u64>,
    now: String,
}

impl Row {
    /// Seconds in the current attempt, once it got here.
    fn took(&self, now: u64) -> Option<u64> {
        self.took
            .or(self.began.map(|began| now.saturating_sub(began)))
    }
}

#[derive(Default)]
struct Lines {
    first: u64,
    kept: VecDeque<String>,
}

impl Lines {
    fn push(&mut self, line: String) {
        if self.kept.len() == LINES {
            self.kept.pop_front();
            self.first += 1;
        }
        self.kept.push_back(line);
    }

    /// The lines from `sent` on, which then points past them.
    fn news(&self, sent: &mut u64) -> Value {
        let from = (*sent).max(self.first);
        let lines: Vec<_> = self
            .kept
            .iter()
            .skip((from - self.first) as usize)
            .collect();
        *sent = self.first + self.kept.len() as u64;
        json!({ "first": self.first, "from": from, "lines": lines })
    }
}

/// `brew bundle --verbose`, which announces every app before it starts.
#[derive(Default)]
struct Brew {
    planned: u64,
    installed: u64,
    now: Option<String>,
}

impl Brew {
    /// The line to keep, if this is one of Homebrew's own messages.
    fn observe(&mut self, text: &str) -> Option<Option<String>> {
        let one = |prefix: &str| {
            text.strip_prefix(prefix)
                .filter(|rest| !rest.is_empty() && !rest.contains(' '))
                .map(app_name)
        };
        if let Some(name) = one("Installing Cask ") {
            let position = self.installed + 1;
            self.now = Some(if self.planned > 1 {
                format!(
                    "Installing {name}, {} of {}",
                    position.min(self.planned),
                    self.planned
                )
            } else {
                format!("Installing {name}")
            });
            return Some(Some(format!("Installing {name}")));
        }
        if one("Installing ").is_some() {
            self.planned += 1;
            return Some(None);
        }
        if text.starts_with("Fetching downloads for: ") {
            self.now = Some(format!("Downloading {} apps", self.planned.max(1)));
            return Some(self.now.clone());
        }
        if let Some(name) = one("Using ") {
            return Some(Some(format!("{name} is already installed")));
        }
        if let Some(rest) = text.strip_prefix('✔') {
            // "✔︎ Cask google-chrome (143.0)"
            let mut words = rest
                .split_whitespace()
                .skip_while(|word| !word.is_ascii())
                .skip(1);
            let name = app_name(words.next()?);
            let version = words.next().unwrap_or_default();
            return Some(Some(
                format!("Downloaded {name} {version}").trim_end().into(),
            ));
        }
        let name = text
            .strip_suffix(" was successfully installed!")?
            .split_whitespace()
            .last()?;
        self.installed += 1;
        self.now = None;
        Some(Some(format!("Installed {}", app_name(name))))
    }
}

/// "google-chrome" as "Google Chrome"
fn app_name(token: &str) -> String {
    let token = token.rsplit('/').next().unwrap_or(token);
    token.split('-').map(capital).collect::<Vec<_>>().join(" ")
}

/// The number in a redrawn line that moves only when the work does: the one
/// before "%", as in "Downloading iOS 27.0 Simulator: 12.3%", or else the first,
/// as in "Downloading... (12.3 MB of 838.9 MB downloaded)" and the first column
/// of curl's meter. A stalled curl goes on redrawing its clock and speeds.
fn reached(line: &str) -> &str {
    let number = |c: char| c.is_ascii_digit() || c == '.';
    if let Some((before, _)) = line.split_once('%') {
        return &before[before.trim_end_matches(number).len()..];
    }
    let from = line.find(|c: char| c.is_ascii_digit());
    let rest = &line[from.unwrap_or(line.len())..];
    &rest[..rest.len() - rest.trim_start_matches(number).len()]
}

impl Progress {
    /// Another attempt starts from the first step. What earlier attempts
    /// printed stays readable in its row.
    pub fn begin(&mut self, started: u64) {
        // Nobody was there to see an attempt that failed before the login.
        if self.ended.is_none() && self.broke {
            self.fail();
        }
        // A killed attempt has no recorded end, only its last sign of life. That
        // can already be a line of this attempt.
        let ended = self.ended.take().unwrap_or(self.active).min(started);
        self.tries += 1;
        self.began = started;
        self.active = started;
        self.waiting = false;
        self.broke = false;
        for row in &mut self.rows {
            row.before += row.took(ended).unwrap_or(0);
            (row.began, row.took) = (None, None);
        }
        self.enter(0, started);
    }

    fn enter(&mut self, step: usize, now: u64) {
        self.paused = false;
        self.step = step;
        self.nix = Nix::default();
        self.forget();
        let row = &mut self.rows[step];
        row.began = Some(now);
        row.now = "Starting".into();
        if !row.lines.kept.is_empty() {
            row.lines.push(format!("Try {}", self.tries));
        }
    }

    /// What Homebrew said, or a problem setup got past, explains no later failure.
    fn forget(&mut self) {
        self.brew = None;
        self.problem = None;
        self.warning = None;
        self.command = None;
    }

    pub fn observe(&mut self, line: &str, now: u64) {
        if let Some(json) = line.strip_prefix("@nix ") {
            let mut said = Vec::new();
            if self.nix.observe(json, now, &mut said) {
                self.active = now;
            }
            for text in said {
                self.say(text);
            }
            return;
        }
        self.active = now;
        if let Some(marker) = line.strip_prefix("@setup ") {
            return self.mark(marker, now);
        }
        let Some(text) = plain(line) else { return };
        // The wizard's "▸ Stage 3/6 · Name  (~13 min left)" counts its own
        // stages and guesses a time.
        let text = match text
            .strip_prefix("▸ Stage ")
            .and_then(|s| s.split_once(" · "))
        {
            Some((_, name)) => name.split("  (~").next().unwrap_or(name),
            None => text.strip_prefix("==> ").unwrap_or(&text),
        };
        // The header already shows the failure and the countdown.
        if text.starts_with("Bootstrap failed (exit ") {
            return;
        }
        if text.starts_with("Homebrew bundle") {
            self.brew = Some(Brew::default());
        }
        match self.brew.as_mut().and_then(|brew| brew.observe(text)) {
            Some(None) => {}
            Some(Some(text)) => self.say(text),
            None => self.say(text.into()),
        }
    }

    /// A line that is not finished yet: a download that redraws how far it is.
    pub fn redraw(&mut self, line: &str, now: u64) {
        let Some(text) = plain(line) else { return };
        if self.reached == reached(&text) {
            return;
        }
        self.reached = reached(&text).into();
        self.active = now;
        // curl's meter is columns of numbers that say nothing to a person.
        if !text.starts_with(|c: char| c.is_ascii_digit()) {
            self.rows[self.step].now = text;
        }
    }

    fn mark(&mut self, marker: &str, now: u64) {
        if let Some(command) = marker.strip_prefix("failed ") {
            self.broke = true;
            // The innermost script reports first. "exit" ends a script that
            // has already said why.
            if !command.starts_with("exit ") {
                self.command.get_or_insert_with(|| tidy(command));
            }
            return;
        }
        match marker {
            "waiting" if self.step == 0 => {
                self.waiting = true;
                self.say("Waiting for Apple to send this Mac's settings".into());
            }
            "paused" => {
                self.paused = true;
                let row = &mut self.rows[self.step];
                row.took = row.took(now);
            }
            _ => {
                let Some(next) = index(marker) else { return };
                if std::mem::take(&mut self.waiting) {
                    self.say("The settings have arrived".into());
                }
                if next > self.step {
                    let row = &mut self.rows[self.step];
                    row.took = row.took(now);
                    self.enter(next, now);
                } else {
                    // The final rebuild repeats earlier markers. It is still
                    // the final step, and its Homebrew run is over.
                    self.forget();
                }
                if self
                    .failure
                    .as_ref()
                    .is_some_and(|failure| next > failure.step)
                {
                    self.failure = None;
                }
            }
        }
    }

    fn say(&mut self, text: String) {
        // Setup's own message names the cause best. Of several other errors
        // the first is the cause and the rest are its consequences.
        let cause = |prefix: &str| {
            let head = text.get(..prefix.len())?;
            let cause = text[prefix.len()..].trim();
            (head == prefix && !cause.is_empty()).then(|| cause.to_owned())
        };
        // The password reader puts its own name first: "onepassword-connect-read: ERROR: ".
        let ours = cause("ERROR: ").or_else(|| {
            let (name, cause) = text.split_once(": ERROR: ")?;
            (!name.contains(' ')).then(|| capital(cause))
        });
        let text = if let Some(cause) = ours {
            self.problem.insert(cause).clone()
        } else {
            let other = ["error: ", "Error: ", "fatal: "]
                .into_iter()
                .find_map(cause);
            if let Some(cause) = other {
                self.problem.get_or_insert(capital(&cause));
            }
            text
        };
        // A wizard step can fail on a warning, which is then its last line.
        self.warning = text.strip_prefix("⚠ ").map(str::to_owned);
        let row = &mut self.rows[self.step];
        row.now.clone_from(&text);
        row.lines.push(text);
    }

    /// Follow the private state: an attempt's clock stops when it does. The
    /// state is of the attempt that began at `started`, and can lag behind the
    /// log, where the next one already runs. Returns what holds for that one.
    pub fn settle(&mut self, outcome: Outcome, started: u64, now: u64) -> Outcome {
        if started < self.began {
            return Outcome::Running;
        }
        match outcome {
            Outcome::Running => self.ended = None,
            _ if self.ended.is_some() => {}
            Outcome::Done => self.ended = Some(now),
            Outcome::Failed(_) => {
                self.ended = Some(now);
                self.fail();
            }
        }
        outcome
    }

    fn fail(&mut self) {
        let before = self
            .failure
            .take()
            .filter(|failure| failure.step == self.step);
        self.failure = Some(Failure {
            step: self.step,
            times: before.map_or(0, |failure| failure.times) + 1,
            problem: self.problem.clone().or_else(|| self.warning.clone()),
            command: self.command.clone(),
        });
    }

    pub fn idle(&self, now: u64) -> u64 {
        if self.paused {
            return 0;
        }
        now.saturating_sub(self.active)
    }

    /// The step that keeps failing. A retry on its way there changes nothing.
    fn hopeless(&self) -> Option<&Failure> {
        self.failure
            .as_ref()
            .filter(|failure| failure.times >= HOPELESS)
    }

    fn state(&self, index: usize, outcome: Outcome) -> &'static str {
        if index == self.step && outcome != Outcome::Done {
            return match outcome {
                Outcome::Failed(_) => "failed",
                _ => "working",
            };
        }
        if index > self.step {
            let failed = self.hopeless().is_some_and(|failure| failure.step == index);
            return if failed { "failed" } else { "waiting" };
        }
        if self.rows[index].began.is_none() {
            return "skipped";
        }
        "done"
    }

    /// One message for the window: facts, which the page puts into words.
    /// `xcode` is "coming", "installed" or "ready", and no step of setup, which
    /// never waits for it. `processes` is what setup runs right now, when
    /// somebody looked: an empty list means setup itself is gone.
    pub fn view(
        &self,
        now: u64,
        outcome: Outcome,
        xcode: &str,
        processes: Option<&[Running]>,
        sent: &mut [u64; STEPS.len()],
    ) -> Value {
        let idle = self.idle(now);
        let stuck = idle >= STUCK;
        let hopeless = self.hopeless();
        let phase = match outcome {
            Outcome::Done => "done",
            Outcome::Failed(_) => "failed",
            Outcome::Running if processes.is_some_and(<[_]>::is_empty) => "stopped",
            Outcome::Running if self.waiting => "waiting",
            Outcome::Running if stuck => "stuck",
            Outcome::Running => "running",
        };
        let busy = matches!(phase, "running" | "stuck");
        let brew = self.brew.as_ref().and_then(|brew| brew.now.clone());
        let building = self.nix.summary();
        let mut jobs = Vec::new();
        if busy {
            jobs = self.nix.running(now);
            if jobs.is_empty() {
                jobs = processes.unwrap_or_default().to_vec();
            }
        }
        // What a quiet setup waits for. The process Homebrew runs says less
        // than the app it is for.
        let still = match (&building, &brew) {
            (None, Some(app)) if busy => Some(app.clone()),
            _ => jobs.first().map(|job| job.label.clone()),
        };
        let more = jobs.len().saturating_sub(JOBS);
        jobs.truncate(JOBS);

        let end = self.ended.unwrap_or(now);
        let rows: Vec<_> = STEPS
            .iter()
            .zip(&self.rows)
            .zip(sent.iter_mut())
            .enumerate()
            .map(|(index, ((id, row), sent))| {
                let state = self.state(index, outcome);
                let took = row.took(end).map(|took| row.before + took);
                let mut view = row.lines.news(sent);
                view["id"] = json!(id);
                view["state"] = json!(state);
                view["seconds"] = json!(took.filter(|_| state != "waiting"));
                view["now"] = json!((state == "working").then(|| {
                    building
                        .clone()
                        .or(brew.clone())
                        .unwrap_or_else(|| row.now.clone())
                }));
                view
            })
            .collect();

        // What the steps took, not the hours a Mac waited for somebody.
        let total: u64 = self
            .rows
            .iter()
            .map(|row| row.before + row.took(end).unwrap_or(0))
            .sum();
        let done = outcome == Outcome::Done;
        // Nobody works on a Mac that is not ready, unless they chose to. A
        // finished one shows that it is, until they start using it.
        let locked = !self.taken;
        json!({
            // The app itself reads these three.
            "phase": phase,
            "open": (!done).then_some(hopeless.map_or(self.step, |failure| failure.step)),
            "locked": locked,
            "attempt": self.tries,
            "step": self.step,
            "total": total,
            "idle": idle,
            "still": still,
            "jobs": jobs
                .iter()
                .map(|job| json!({
                    "label": job.label,
                    "seconds": job.seconds,
                    "output": job.output,
                }))
                .collect::<Vec<_>>(),
            "more": more,
            "retry": match outcome {
                Outcome::Failed(seconds) => Some(seconds),
                _ => None,
            },
            "failure": self.failure.as_ref().map(|failure| json!({
                "step": failure.step,
                "times": failure.times,
                "hopeless": hopeless.is_some(),
                "problem": failure.problem,
                "command": failure.command,
            })),
            "xcode": xcode,
            "rows": rows,
        })
    }

    pub const NOTHING_SENT: [u64; STEPS.len()] = [0; STEPS.len()];
}
