use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    WaitingForSettings,
    #[default]
    Preparing,
    Tools,
    Nix,
    Clone,
    Enrollment,
    Warp,
    Secrets,
    Build,
    Apps,
    Xcode,
    Final,
}

const STEPS: [(Step, &str); 10] = [
    (Step::Tools, "Command Line Tools"),
    (Step::Nix, "Nix install"),
    (Step::Clone, "Repository clone"),
    (Step::Enrollment, "Connect enrollment"),
    (Step::Warp, "Cloudflare WARP"),
    (Step::Secrets, "Secrets"),
    (Step::Build, "nix-darwin build"),
    (Step::Apps, "Homebrew apps"),
    (Step::Xcode, "Xcode"),
    (Step::Final, "Final checks"),
];

pub fn titles() -> impl ExactSizeIterator<Item = &'static str> {
    STEPS.into_iter().map(|(_, title)| title)
}

// Apple delivers WARP and Xcode independently of setup.
pub const REQUIRED: usize = STEPS.len() - 2;

// Only the private root state can finish or fail an attempt.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Running,
    Failed(u64),
    Done,
}

#[derive(Default)]
pub struct Progress {
    pub warp_delivered: bool,
    step: Step,
    nix: Nix,
    apps: u64,
    ready: bool,
    problem: Option<&'static str>,
}

impl Progress {
    pub fn header(&self, idle: u64, outcome: Outcome) -> (&'static str, String) {
        if self.step == Step::WaitingForSettings && outcome == Outcome::Running {
            let mut body = String::from(
                r#"Apple is still sending this Mac's setup settings from the "nix-config travel-mac" list in Apple Business. This normally takes a few minutes. Setup continues by itself as soon as they arrive."#,
            );
            // The wait emits just one log entry until the settings arrive.
            if idle >= 60 {
                body.push_str(r#"<br>If it says "Waiting for Apple" for more than a minute, check that the Mac is on the "nix-config travel-mac" list (step 10)."#);
            }
            return ("Waiting for Apple", body);
        }
        let body = if outcome == Outcome::Done {
            "Setup has finished. You can close this window."
        } else {
            "Setting up your Mac. Keep it powered on and connected to the network."
        };
        ("Setup Your Mac", body.into())
    }

    pub fn observe(&mut self, line: &str) {
        let next = match line {
            "@setup waiting" if self.step == Step::Preparing => {
                self.step = Step::WaitingForSettings;
                return;
            }
            "@setup preparing" => Step::Preparing,
            "@setup tools" => Step::Tools,
            "@setup nix" => Step::Nix,
            "@setup clone" => Step::Clone,
            "@setup enrollment" => Step::Enrollment,
            "@setup secrets" => Step::Secrets,
            "@setup build" => Step::Build,
            "@setup apps" => Step::Apps,
            "@setup xcode" => Step::Xcode,
            "@setup final" => Step::Final,
            "@setup xcode-ready" => {
                self.ready = self.step >= Step::Xcode;
                return;
            }
            "ERROR: Waiting for device settings." => {
                self.problem = Some("Waiting for Apple to deliver setup settings");
                return;
            }
            "ERROR: Waiting for network." => {
                self.problem = Some("No network connection");
                return;
            }
            "ERROR: Connect request failed." | "ERROR: Cannot read the managed Connect item." => {
                self.problem = Some("Could not retrieve setup credentials");
                return;
            }
            _ => {
                if self.step == Step::Build {
                    if let Some(json) = line.strip_prefix("@nix ") {
                        self.nix.observe(json);
                    }
                } else if self.step == Step::Apps {
                    if let Some(token) = line.strip_prefix("==> Installing Cask ") {
                        if !token.is_empty()
                            && token
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-_.+@/".contains(&b))
                        {
                            self.apps += 1;
                        }
                    }
                }
                return;
            }
        };
        // The final rebuild runs Homebrew and postActivation again.
        self.step = self.step.max(next);
    }

    // Everything visible is a fixed label or a measurement. In particular,
    // neither a cask token nor a derivation name is safe to interpolate.
    pub fn commands(&self, delivered: bool, idle: u64, outcome: Outcome) -> Vec<String> {
        let mut commands = Vec::new();
        let mut completed = 0;
        let mut current = "Preparing setup";
        for (index, (step, title)) in STEPS.into_iter().enumerate() {
            if step == self.step {
                current = title;
            }
            let (status, text) = if step == self.step && matches!(outcome, Outcome::Failed(_)) {
                ("fail", "Interrupted")
            } else if step == Step::Warp {
                // The HTTPS Connect request proves nothing about the tunnel.
                (
                    "pending",
                    if self.warp_delivered {
                        "Delivered"
                    } else {
                        "Waiting"
                    },
                )
            } else if step == Step::Xcode {
                if delivered && self.ready {
                    ("success", "Ready")
                } else if delivered {
                    ("pending", "Delivered")
                } else {
                    ("pending", "Waiting")
                }
            } else if step < self.step || outcome == Outcome::Done {
                ("success", "Done")
            } else if step == self.step {
                ("wait", "Working")
            } else {
                ("pending", "Waiting")
            };
            if status == "success" && step != Step::Xcode {
                completed += 1;
            }
            commands.push(format!(
                "listitem: index: {index}, status: {status}, statustext: {text}"
            ));
        }
        commands.push(format!("progress: {completed}"));
        let error = self
            .problem
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Error during {current}"));
        let message = match outcome {
            Outcome::Done => "Your Mac is ready".to_owned(),
            Outcome::Failed(0) => format!("{error} · Waiting for retry"),
            Outcome::Failed(seconds) => format!("{error} · Retrying in {seconds} s"),
            Outcome::Running if self.step == Step::WaitingForSettings => "Waiting".into(),
            Outcome::Running => {
                let detail = match self.step {
                    Step::Build => self.nix.detail(),
                    Step::Apps if self.apps > 0 => format!("Installing app {}", self.apps),
                    _ => current.to_owned(),
                };
                format!("{detail} · Last activity {idle} s ago")
            }
        };
        commands.push(format!("progresstext: {message}"));
        let (title, body) = self.header(idle, outcome);
        commands.push(format!("title: {title}"));
        commands.push(format!("message: {body}"));
        if outcome == Outcome::Done {
            commands.push("button1text: Done".into());
            commands.push("button1: enable".into());
        }
        commands
    }
}

#[derive(Default)]
struct Nix {
    activities: HashMap<u64, Activity>,
    paths: Option<Counts>,
    builds: Option<Counts>,
    bytes: u64,
    started: u64,
}

enum Activity {
    Paths,
    Builds,
    Transfer(u64),
}

struct Counts {
    done: u64,
    expected: u64,
    running: u64,
    failed: u64,
}

impl Counts {
    fn parse(fields: &Value) -> Option<Self> {
        Some(Self {
            done: fields[0].as_u64()?,
            expected: fields[1].as_u64()?,
            running: fields[2].as_u64()?,
            failed: fields[3].as_u64()?,
        })
    }

    fn summary(&self) -> String {
        let mut text = self.done.to_string();
        if self.expected > 0 {
            text.push_str(&format!("/{}", self.expected));
        }
        if self.running > 0 {
            text.push_str(&format!(" +{} running", self.running));
        }
        if self.failed > 0 {
            text.push_str(&format!(" ({} failed)", self.failed));
        }
        text
    }
}

impl Nix {
    fn observe(&mut self, json: &str) {
        let Ok(event) = serde_json::from_str::<Value>(json) else {
            return;
        };
        let Some(id) = event["id"].as_u64() else {
            return;
        };
        let fields = &event["fields"];
        match (event["action"].as_str(), event["type"].as_u64()) {
            (Some("stop"), _) => {
                self.activities.remove(&id);
            }
            (Some("start"), Some(kind)) => {
                let activity = match kind {
                    101 => Activity::Transfer(0),
                    103 => Activity::Paths,
                    104 => Activity::Builds,
                    105 if fields[0].as_str().is_some_and(|drv| drv.ends_with(".drv")) => {
                        self.started += 1;
                        return;
                    }
                    _ => return,
                };
                if self.activities.len() < 4096 {
                    self.activities.insert(id, activity);
                }
            }
            (Some("result"), Some(105)) => {
                let Some(counts) = Counts::parse(fields) else {
                    return;
                };
                match self.activities.get_mut(&id) {
                    Some(Activity::Paths) => self.paths = Some(counts),
                    Some(Activity::Builds) => self.builds = Some(counts),
                    Some(Activity::Transfer(previous)) => {
                        // Progress reports are cumulative per transfer.
                        self.bytes = self
                            .bytes
                            .saturating_add(counts.done.saturating_sub(*previous));
                        *previous = counts.done;
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }

    fn detail(&self) -> String {
        let mut parts = Vec::new();
        if let Some(paths) = &self.paths {
            parts.push(format!("Paths {}", paths.summary()));
        }
        if let Some(builds) = &self.builds {
            parts.push(format!("Builds {}", builds.summary()));
        } else if self.started > 0 {
            parts.push(format!("Builds started {}", self.started));
        }
        if self.bytes > 0 {
            parts.push(format!("{:.1} MiB", self.bytes as f64 / 1_048_576.0));
        }
        if parts.is_empty() {
            "Building nix-darwin".into()
        } else {
            parts.join(" · ")
        }
    }
}
