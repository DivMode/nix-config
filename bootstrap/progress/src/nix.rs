//! Nix's `--log-format internal-json` events, in plain words. The numbers are
//! ActivityType and ResultType in Nix's src/libutil/include/nix/util/logging.hh.

use crate::text::{capital, span, tidy};
use serde_json::Value;
use std::collections::HashMap;

/// Enough for every job Nix runs at once. A lost `stop` cannot grow it further.
const LIVE: usize = 4096;
/// One message can carry a whole build log.
const MESSAGE_LINES: usize = 60;

#[derive(Default)]
pub struct Nix {
    live: HashMap<u64, Activity>,
    builds: Counts,
    downloads: Counts,
    failed: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Builds,
    Downloads,
    Build,
    Download,
    /// The network transfer of the download with this id.
    Transfer(u64),
    Task,
}

struct Activity {
    kind: Kind,
    name: String,
    began: u64,
    output: String,
    counts: Counts,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Counts {
    done: u64,
    expected: u64,
    failed: u64,
}

impl Counts {
    fn parse(fields: &Value) -> Option<Self> {
        Some(Self {
            done: fields[0].as_u64()?,
            expected: fields[1].as_u64()?,
            failed: fields[3].as_u64()?,
        })
    }

    /// ", 834 of 860": the one being worked on, not the number finished.
    fn position(self) -> String {
        match self.expected {
            0 | 1 => String::new(),
            all => format!(", {} of {all}", (self.done + 1).min(all)),
        }
    }
}

/// Something running now, since when, and the last thing it printed.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    pub label: String,
    pub seconds: u64,
    pub output: String,
}

impl Nix {
    /// Adds the lines worth keeping to `said`. False when nothing moved: Nix
    /// repeats a stalled download's unchanged counters, and that is not work.
    pub fn observe(&mut self, json: &str, now: u64, said: &mut Vec<String>) -> bool {
        let Ok(event) = serde_json::from_str::<Value>(json) else {
            return false;
        };
        let action = event["action"].as_str();
        if action == Some("msg") {
            return message(&event, said);
        }
        let Some(id) = event["id"].as_u64() else {
            return false;
        };
        match (action, event["type"].as_u64()) {
            (Some("start"), Some(kind)) => self.start(id, kind, &event, now),
            (Some("stop"), _) => self.stop(id, now, said),
            (Some("result"), Some(101)) => {
                if let Some(activity) = self.live.get_mut(&id) {
                    activity.output = tidy(event["fields"][0].as_str().unwrap_or_default());
                }
            }
            (Some("result"), Some(105)) => return self.count(id, &event["fields"]),
            // 106 alternates between the same two expected sizes.
            _ => return false,
        }
        true
    }

    fn start(&mut self, id: u64, kind: u64, event: &Value, now: u64) {
        let field = |index: usize| event["fields"][index].as_str().unwrap_or_default();
        let text = event["text"].as_str().unwrap_or_default();
        let (kind, name) = match kind {
            100 => {
                let verb = if field(1).starts_with("http") {
                    "Downloading"
                } else {
                    "Copying"
                };
                (Kind::Download, format!("{verb} {}", package(field(0))))
            }
            101 if !field(0).ends_with(".narinfo") => {
                let parent = event["parent"].as_u64().unwrap_or_default();
                let host = field(0).split('/').nth(2).unwrap_or("the network");
                if self.live.contains_key(&parent) {
                    (Kind::Transfer(parent), String::new())
                } else {
                    (Kind::Task, format!("Downloading from {host}"))
                }
            }
            103 => {
                self.downloads = Counts::default();
                (Kind::Downloads, String::new())
            }
            104 => {
                self.builds = Counts::default();
                (Kind::Builds, String::new())
            }
            105 => (
                Kind::Build,
                format!("{} {}", building(field(0)), package(field(0))),
            ),
            0 if text.starts_with("evaluating") || text.starts_with("checking") => {
                (Kind::Task, "Working out what to build".into())
            }
            0 if text.starts_with("copying") && event["level"].as_u64() <= Some(4) => {
                (Kind::Task, "Copying the setup files".into())
            }
            _ => return,
        };
        if self.live.len() < LIVE {
            self.live.insert(
                id,
                Activity {
                    kind,
                    name,
                    began: now,
                    output: String::new(),
                    counts: Counts::default(),
                },
            );
        }
    }

    fn stop(&mut self, id: u64, now: u64, said: &mut Vec<String>) {
        let Some(activity) = self.live.remove(&id) else {
            return;
        };
        let (verb, name) = activity.name.split_once(' ').unwrap_or_default();
        let (done_verb, do_verb) = match verb {
            "Downloading" => ("Downloaded", "download"),
            _ => ("Built", "build"),
        };
        let Counts { done, expected, .. } = activity.counts;
        match activity.kind {
            // A stop does not say how it ended. The failure count does, first.
            Kind::Build if self.failed > 0 => {
                self.failed -= 1;
                said.push(format!("Could not {do_verb} {name}"));
            }
            Kind::Build => said.push(format!(
                "{done_verb} {name} ({})",
                span(now.saturating_sub(activity.began))
            )),
            Kind::Download if expected > 0 && done >= expected => {
                said.push(format!("Downloaded {name}"));
            }
            _ => {}
        }
    }

    fn count(&mut self, id: u64, fields: &Value) -> bool {
        let (Some(counts), Some(activity)) = (Counts::parse(fields), self.live.get_mut(&id)) else {
            return false;
        };
        let before = std::mem::replace(&mut activity.counts, counts);
        match activity.kind {
            Kind::Builds => {
                self.failed += counts.failed.saturating_sub(before.failed);
                self.builds = counts;
            }
            Kind::Downloads => self.downloads = counts,
            Kind::Transfer(parent) if counts.expected >= 1_000_000 => {
                if let Some(download) = self.live.get_mut(&parent) {
                    let mb = |bytes: u64| bytes as f64 / 1e6;
                    download.output =
                        format!("{:.1} of {:.1} MB", mb(counts.done), mb(counts.expected));
                }
            }
            _ => {}
        }
        counts != before
    }

    /// What is running, oldest first: builds, else downloads, else the rest.
    fn current(&self) -> Vec<&Activity> {
        for kind in [Kind::Build, Kind::Download, Kind::Task] {
            let mut live: Vec<_> = self.live.iter().filter(|(_, a)| a.kind == kind).collect();
            if !live.is_empty() {
                live.sort_by_key(|(id, activity)| (activity.began, **id));
                return live.into_iter().map(|(_, activity)| activity).collect();
            }
        }
        Vec::new()
    }

    pub fn running(&self, now: u64) -> Vec<Running> {
        self.current()
            .into_iter()
            .map(|activity| Running {
                label: activity.name.clone(),
                seconds: now.saturating_sub(activity.began),
                output: activity.output.clone(),
            })
            .collect()
    }

    /// "Building kache, 834 of 860"
    pub fn summary(&self) -> Option<String> {
        let first = *self.current().first()?;
        let position = match first.kind {
            Kind::Build => self.builds.position(),
            Kind::Download => self.downloads.position(),
            _ => String::new(),
        };
        Some(first.name.clone() + &position)
    }
}

fn message(event: &Value, said: &mut Vec<String>) -> bool {
    if event["level"].as_u64() > Some(3) {
        return false;
    }
    let text = event["msg"].as_str().unwrap_or_default();
    said.extend(text.lines().filter_map(plain).take(MESSAGE_LINES));
    true
}

/// One line of ordinary output. Also reads Nix's own text log, which the final
/// rebuild prints. None for a blank line or one entry of a list of store paths.
/// None also for a warning about the configuration, whose other lines Nix
/// indents by 20: it is for whoever maintains that, and stays in the log.
pub fn plain(line: &str) -> Option<String> {
    let indent = line.len() - line.trim_start().len();
    let text = tidy(line);
    if line[indent..].starts_with("/nix/store/")
        || indent >= 20
        || text.starts_with("evaluation warning: ")
    {
        return None;
    }
    let quoted = |prefix: &str| Some(text.strip_prefix(prefix)?.split_once('\'')?.0.to_owned());
    if let Some(name) = quoted("building '") {
        let drv = line.split('\'').nth(1).unwrap_or_default();
        return Some(format!("{} {}", building(drv), versioned(&name)));
    }
    if let Some(name) = quoted("copying path '") {
        return Some(format!("Downloading {}", versioned(&name)));
    }
    if text.starts_with("th") && text.contains(" will be ") {
        // "these 860 derivations will be built:", some of which are downloads
        let text = text
            .replace(" built", " prepared")
            .replace("derivation", "package")
            .replace("path", "package");
        return Some(capital(text.trim_end_matches(':')));
    }
    (!text.is_empty()).then_some(text)
}

/// Nix also "builds" a file it only downloads. Such a .drv names the hash that the
/// file must have, as the fourth part of its first output:
/// `Derive([("out","/nix/store/...","sha256","6e5a..."`. Any other leaves it empty.
fn building(drv: &str) -> &'static str {
    match std::fs::read_to_string(drv) {
        Ok(text) if text.split('"').nth(7).is_some_and(|hash| !hash.is_empty()) => "Downloading",
        _ => "Building",
    }
}

/// "/nix/store/<hash>-kache-0.14.0.drv" as "kache 0.14.0"
fn package(path: &str) -> String {
    versioned(&tidy(path))
}

fn versioned(name: &str) -> String {
    let name = name.strip_suffix(".drv").unwrap_or(name);
    let version = name
        .match_indices('-')
        .find(|(at, _)| name[at + 1..].starts_with(|c: char| c.is_ascii_digit()));
    match version {
        Some((at, _)) => format!("{} {}", &name[..at], &name[at + 1..]),
        None => name.into(),
    }
}
