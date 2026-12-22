//! What the setup window says, worked out from the setup log.

use crate::nix::{plain, Nix, Running};
use crate::text::{capital, span, tidy};
use serde_json::{json, Value};
use std::collections::VecDeque;

/// The `@setup` marker a script prints as each step begins, and the row's name.
/// The scripts run them in this order, and the final rebuild repeats some.
const STEPS: [(&str, &str); 11] = [
    ("preparing", "Getting ready"),
    ("tools", "Apple's command line tools"),
    ("clone", "Setup files"),
    ("nix", "Nix, which installs the rest"),
    ("enrollment", "Access to your passwords"),
    ("network", "Cloudflare app"),
    ("secrets", "Your private settings"),
    ("build", "Building your Mac's system"),
    ("apps", "Apps"),
    // Homebrew runs before the rest of the activation, so this step also
    // applies the person's own settings.
    (XCODE, "Your settings and Xcode"),
    ("final", "Final checks"),
];
const XCODE: &str = "xcode";

fn index(marker: &str) -> Option<usize> {
    STEPS.iter().position(|step| step.0 == marker)
}

/// Lines kept for each step. The complete text stays in the setup log.
pub const LINES: usize = 5000;
/// Running jobs named under the live text.
const JOBS: usize = 4;
/// Without news for this long, the header says what is still running.
const QUIET: u64 = 60;
/// Without news for this long, setup counts as stuck and the Mac is unlocked.
const STUCK: u64 = 5 * 60;
/// Failures in a row at one step before the window says a retry won't help.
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
    /// When the first attempt this reader saw began.
    started: Option<u64>,
    /// When the current attempt stopped, for any reason.
    ended: Option<u64>,
    tries: u64,
    active: u64,
    step: usize,
    rows: [Row; STEPS.len()],
    waiting: bool,
    xcode_ready: bool,
    problem: Option<String>,
    warning: Option<String>,
    command: Option<String>,
    failure: Option<Failure>,
    nix: Nix,
    brew: Option<Brew>,
}

/// The last failure, until an attempt gets past its step.
struct Failure {
    step: usize,
    times: u64,
    reason: String,
}

#[derive(Default)]
struct Row {
    /// Kept across attempts, so a retry does not erase why the last one failed.
    lines: Lines,
    began: Option<u64>,
    took: Option<u64>,
    now: String,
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

/// Setup's own errors that need more than their text.
fn explain(cause: &str) -> String {
    match cause {
        "Waiting for network." => "This Mac is not connected to the internet.",
        "Waiting for device settings." => "Apple has not sent this Mac's settings yet.",
        "Connect request failed." | "Cannot read the managed Connect item." => {
            "The server that keeps your passwords did not answer correctly."
        }
        cause => cause,
    }
    .into()
}

impl Progress {
    /// Another attempt starts from the first step. What earlier attempts
    /// printed stays readable in its row.
    pub fn begin(&mut self, started: u64) {
        self.started.get_or_insert(started);
        self.ended = None;
        self.tries += 1;
        self.active = started;
        self.waiting = false;
        self.xcode_ready = false;
        for row in &mut self.rows {
            (row.began, row.took) = (None, None);
        }
        self.enter(0, started);
    }

    fn enter(&mut self, step: usize, now: u64) {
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

    fn mark(&mut self, marker: &str, now: u64) {
        if let Some(command) = marker.strip_prefix("failed ") {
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
            "xcode-ready" => self.xcode_ready |= Some(self.step) >= index(XCODE),
            _ => {
                let Some(next) = index(marker) else { return };
                if std::mem::take(&mut self.waiting) {
                    self.say("The settings have arrived".into());
                }
                if next > self.step {
                    let row = &mut self.rows[self.step];
                    row.took = row.began.map(|began| now.saturating_sub(began));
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
            (head == prefix && !cause.is_empty()).then(|| explain(cause))
        };
        let text = if let Some(cause) = cause("ERROR: ") {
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

    /// Follow the private state: an attempt's clock stops when it does.
    pub fn settle(&mut self, outcome: Outcome, now: u64) {
        match outcome {
            Outcome::Running => self.ended = None,
            _ if self.ended.is_some() => {}
            Outcome::Done => self.ended = Some(now),
            Outcome::Failed(_) => {
                self.ended = Some(now);
                let before = self
                    .failure
                    .take()
                    .filter(|failure| failure.step == self.step);
                self.failure = Some(Failure {
                    step: self.step,
                    times: before.map_or(0, |failure| failure.times) + 1,
                    reason: self.reason(),
                });
            }
        }
    }

    pub fn idle(&self, now: u64) -> u64 {
        now.saturating_sub(self.active)
    }

    fn reason(&self) -> String {
        let reason = self
            .problem
            .clone()
            .or_else(|| self.warning.clone())
            .or_else(|| Some(format!("This command failed: {}", self.command.as_ref()?)))
            .unwrap_or_else(|| format!("\"{}\" did not finish", STEPS[self.step].1));
        if reason.ends_with(['.', '!', '?']) {
            reason
        } else {
            reason + "."
        }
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
        // Setup finishes without Xcode, which Apple sends on its own schedule.
        if STEPS[index].0 == XCODE && !self.xcode_ready {
            return "later";
        }
        if self.rows[index].began.is_none() {
            return "skipped";
        }
        "done"
    }

    /// One message for the window. `processes` is what setup runs right now,
    /// when somebody looked: an empty list means setup itself is gone.
    pub fn view(
        &self,
        now: u64,
        outcome: Outcome,
        xcode_delivered: bool,
        processes: Option<&[Running]>,
        sent: &mut [u64; STEPS.len()],
    ) -> Value {
        let all = STEPS.len();
        let end = self.ended.unwrap_or(now);
        let stopped = outcome == Outcome::Running && processes.is_some_and(<[_]>::is_empty);
        let stuck = self.idle(now) >= STUCK;
        let hopeless = self.hopeless();
        let reason = self
            .failure
            .as_ref()
            .map_or_else(String::new, |f| f.reason.clone());
        let mut running = self.nix.running(now);
        if running.is_empty() {
            running = processes.unwrap_or_default().to_vec();
        }
        if outcome != Outcome::Running || stopped || self.waiting {
            running.clear();
        }

        let mut finished = 0;
        let rows: Vec<_> = STEPS
            .iter()
            .zip(&self.rows)
            .zip(sent.iter_mut())
            .enumerate()
            .map(|(index, (((_, title), row), sent))| {
                let state = self.state(index, outcome);
                finished += usize::from(state == "done");
                let now_text = match state {
                    "failed" => reason.clone(),
                    "working" => {
                        let brew = self.brew.as_ref().and_then(|brew| brew.now.clone());
                        self.nix
                            .summary()
                            .or(brew)
                            .unwrap_or_else(|| row.now.clone())
                    }
                    "later" if xcode_delivered => {
                        "Xcode has arrived. The next update finishes it.".into()
                    }
                    "later" => "Apple has not sent Xcode yet. The next update adds it.".into(),
                    "skipped" => "Skipped".into(),
                    _ => String::new(),
                };
                let took = match state {
                    "waiting" | "skipped" => None,
                    _ => row
                        .took
                        .or(row.began.map(|began| end.saturating_sub(began))),
                };
                let mut view = row.lines.news(sent);
                view["title"] = json!(title);
                view["state"] = json!(state);
                view["now"] = json!(now_text);
                view["time"] = json!(took.map(span));
                view
            })
            .collect();

        let step = format!("Step {} of {all}", self.step + 1);
        let step = match self.tries {
            0 | 1 => step,
            tries => format!("{step} · Try {tries}"),
        };
        let again = match outcome {
            Outcome::Failed(seconds @ 1..) => {
                format!("Trying again in {}:{:02}.", seconds / 60, seconds % 60)
            }
            _ => "Trying again now.".into(),
        };
        let (kicker, title, note) = match (outcome, hopeless) {
            (Outcome::Done, _) => (
                if finished == all {
                    format!("All {all} steps finished")
                } else {
                    format!("{finished} of {all} steps finished")
                },
                "Your Mac is ready",
                if self.xcode_ready {
                    "Everything is set up.".into()
                } else {
                    "Everything except Xcode is set up.".into()
                },
            ),
            (Outcome::Running, _) if stopped => (
                step,
                "Setup stopped",
                "It was interrupted, and starts again by itself soon.".into(),
            ),
            (_, Some(failure)) => (
                step,
                "Setup can't fix this by itself",
                format!(
                    "{reason} \"{}\" has failed {} times in a row. {again}",
                    STEPS[failure.step].1, failure.times
                ),
            ),
            (Outcome::Failed(_), _) => (step, "Setup stopped", format!("{reason} {again}")),
            (Outcome::Running, _) if self.waiting => (
                step,
                "Waiting for Apple",
                if self.idle(now) < QUIET {
                    "Setup continues by itself as soon as this Mac's settings arrive.".into()
                } else {
                    "Setup continues by itself as soon as this Mac's settings arrive. If this \
                     lasts, check that the Mac is on the \"nix-config travel-mac\" list in Apple \
                     Business."
                        .to_owned()
                },
            ),
            (Outcome::Running, _) if stuck => (
                step,
                "Setup may be stuck",
                "Nothing has changed for a while. You can use this Mac meanwhile, and setup \
                 carries on if it can."
                    .into(),
            ),
            (Outcome::Running, _) => (
                step,
                "Setting up your Mac",
                "Keep this Mac plugged in and online. You can use it as soon as setup is \
                 finished."
                    .into(),
            ),
        };
        let (tone, activity) = match (outcome, self.idle(now)) {
            (Outcome::Done, _) => ("good", "Finished".into()),
            (Outcome::Failed(_), _) => ("bad", "Stopped".into()),
            _ if stopped => ("bad", "Stopped".into()),
            (_, idle) if self.waiting => ("quiet", format!("Waiting for {}", span(idle))),
            (_, 0..=9) => ("good", "Active now".into()),
            (_, idle @ 10..QUIET) => ("good", format!("Last activity {} ago", span(idle))),
            (_, idle) => {
                let brew = self.brew.as_ref().and_then(|brew| brew.now.as_ref());
                let still = match (self.nix.summary(), brew) {
                    (None, Some(app)) => app.split(',').next(),
                    _ => running.first().map(|first| first.label.as_str()),
                };
                let still = still.map_or_else(String::new, |label| {
                    let (first, rest) = label.split_at(1);
                    format!(", still {}{rest}", first.to_lowercase())
                });
                ("quiet", format!("Quiet for {}{still}", span(idle)))
            }
        };

        let more = running.len().saturating_sub(JOBS);
        let mut jobs: Vec<_> = running
            .iter()
            .take(JOBS)
            .map(|job| {
                let text = format!("{} for {}", job.label, span(job.seconds));
                json!({ "text": text, "output": job.output })
            })
            .collect();
        if more > 0 {
            jobs.push(json!({ "text": format!("and {more} more"), "output": "" }));
        }

        let total = if outcome == Outcome::Done { end } else { now };
        json!({
            "kicker": kicker,
            "title": title,
            "note": note,
            "total": span(total.saturating_sub(self.started.unwrap_or(total))),
            "tone": tone,
            "activity": activity,
            "progress": if outcome == Outcome::Done { all } else { self.step },
            "of": all,
            "current": (outcome != Outcome::Done).then_some(self.step),
            "open": (outcome != Outcome::Done).then_some(hopeless.map_or(self.step, |f| f.step)),
            // Nobody works on this Mac while setup does, and only then.
            "locked": outcome == Outcome::Running && !stopped && !stuck && hopeless.is_none(),
            "jobs": jobs,
            "rows": rows,
        })
    }

    pub const NOTHING_SENT: [u64; STEPS.len()] = [0; STEPS.len()];
}
