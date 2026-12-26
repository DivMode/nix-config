//! What the watch knows, kept in one small file on the internal disk, and the
//! rules for when it tells someone.

use std::fs;
use std::io;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Healthy,
    /// Opening the file on the drive does not return.
    Stalled,
    Denied,
    Missing,
    Failed,
    /// Not tried, because macOS could not be asked whether that is allowed.
    Unchecked,
    /// The internal disk's file did not open either.
    MacSlow,
}

const NAMES: [(State, &str); 7] = [
    (State::Healthy, "healthy"),
    (State::Stalled, "stalled"),
    (State::Denied, "denied"),
    (State::Missing, "missing"),
    (State::Failed, "failed"),
    (State::Unchecked, "unchecked"),
    (State::MacSlow, "mac-slow"),
];

impl State {
    pub fn name(self) -> &'static str {
        NAMES.iter().find(|(state, _)| *state == self).unwrap().1
    }

    fn parse(name: &str) -> Option<State> {
        NAMES
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(state, _)| *state)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Status {
    pub state: State,
    pub volume: String,
    /// When the drive became healthy, or when the trouble began.
    pub since: u64,
    /// When the watch last wrote this, also while a check hangs.
    pub checked: u64,
    /// How long the last check has taken.
    pub took_ms: u64,
    /// Whether this trouble was announced, and when the last one was.
    pub alerted: bool,
    pub alerted_at: u64,
    /// How often announcing this trouble failed.
    pub failed: u64,
    /// The last trouble that ended: what, from, until.
    pub last: Option<(State, u64, u64)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alert {
    Trouble,
    Recovered,
}

/// How often announcing the same trouble is tried when that fails.
const TRIES: u64 = 3;

/// In seconds.
#[derive(Clone, Copy)]
pub struct Rules {
    /// How long trouble has to last before it is announced.
    pub alert_after: u64,
    /// The least time between two announcements of trouble.
    pub cooldown: u64,
}

impl Status {
    /// The status after a result. `began` is when that check started.
    pub fn next(
        previous: Option<&Status>,
        volume: &str,
        state: State,
        (began, now): (u64, u64),
        rules: Rules,
    ) -> (Status, Option<Alert>) {
        let trouble = state != State::Healthy;
        let was_trouble = previous.is_some_and(|p| p.state != State::Healthy);
        let mut next = previous.cloned().unwrap_or(Status {
            state,
            volume: String::new(),
            since: began,
            checked: now,
            took_ms: 0,
            alerted: false,
            alerted_at: 0,
            failed: 0,
            last: None,
        });
        next.state = state;
        next.volume = volume.to_owned();
        next.checked = now;
        // One kind of trouble turning into another is still the same trouble.
        if trouble != was_trouble {
            next.since = if trouble { began } else { now };
            next.alerted = false;
            next.failed = 0;
        }
        let mut alert = None;
        if let Some(previous) = previous.filter(|_| was_trouble && !trouble) {
            next.last = Some((previous.state, previous.since, now));
            alert = previous.alerted.then_some(Alert::Recovered);
        } else if trouble
            && !next.alerted
            && next.failed < TRIES
            && now.saturating_sub(next.since) >= rules.alert_after
            && now >= next.alerted_at.saturating_add(rules.cooldown)
        {
            next.alerted = true;
            next.alerted_at = now;
            alert = Some(Alert::Trouble);
        }
        (next, alert)
    }

    /// Nobody saw the announcement of this trouble. The next try waits for the
    /// cooldown like any other, and its end is not announced without one.
    pub fn alert_failed(&mut self) {
        self.alerted = false;
        self.failed += 1;
    }

    /// Nothing for a file that is missing or that this version cannot read.
    pub fn load(directory: &Path) -> Option<Status> {
        let text = fs::read_to_string(directory.join("status")).ok()?;
        let field = |name: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        };
        let number = |name: &str| field(name)?.parse::<u64>().ok();
        let last = field("last").and_then(|value| {
            let mut parts = value.split(' ');
            Some((
                State::parse(parts.next()?)?,
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
            ))
        });
        Some(Status {
            state: State::parse(field("state")?)?,
            volume: field("volume")?.to_owned(),
            since: number("since")?,
            checked: number("checked")?,
            took_ms: number("took_ms")?,
            alerted: number("alerted")? == 1,
            alerted_at: number("alerted_at")?,
            failed: number("failed")?,
            last,
        })
    }

    pub fn save(&self, directory: &Path) -> io::Result<()> {
        let mut text = format!(
            "state={}\nvolume={}\nsince={}\nchecked={}\ntook_ms={}\nalerted={}\nalerted_at={}\nfailed={}\n",
            self.state.name(),
            self.volume,
            self.since,
            self.checked,
            self.took_ms,
            u8::from(self.alerted),
            self.alerted_at,
            self.failed,
        );
        if let Some((state, from, until)) = self.last {
            text += &format!("last={} {from} {until}\n", state.name());
        }
        // Renamed into place, so a reader never sees half of it.
        let new = directory.join("status.new");
        fs::write(&new, text)?;
        fs::rename(new, directory.join("status"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        alert_after: 45,
        cooldown: 900,
    };

    /// Runs results through the rules: (state, check began, now).
    fn alerts(results: &[(State, u64, u64)]) -> Vec<(u64, Alert)> {
        let mut status = None;
        let mut sent = Vec::new();
        for &(state, began, now) in results {
            let (next, alert) = Status::next(status.as_ref(), "/v", state, (began, now), RULES);
            sent.extend(alert.map(|alert| (now, alert)));
            status = Some(next);
        }
        sent
    }

    #[test]
    fn short_trouble_is_not_announced() {
        use State::*;
        assert_eq!(
            alerts(&[
                (Healthy, 1000, 1000),
                (Stalled, 1060, 1070),
                (Stalled, 1060, 1100),
                (Healthy, 1060, 1104),
                (Denied, 1120, 1120),
                (Healthy, 1180, 1180),
            ]),
            []
        );
    }

    #[test]
    fn trouble_is_announced_once_and_so_is_its_end() {
        use State::*;
        assert_eq!(
            alerts(&[
                (Healthy, 1000, 1000),
                (Stalled, 1060, 1070),
                (Stalled, 1060, 1105),
                (Stalled, 1060, 1660),
                // Another check, and another kind of trouble.
                (Missing, 9000, 9000),
                (Healthy, 9060, 9060),
                (Healthy, 9120, 9120),
            ]),
            [(1105, Alert::Trouble), (9060, Alert::Recovered)]
        );
    }

    #[test]
    fn trouble_that_comes_and_goes_waits_for_the_cooldown() {
        use State::*;
        assert_eq!(
            alerts(&[
                (Stalled, 1000, 1045),
                (Healthy, 1000, 1050),
                // Back within 15 minutes: not announced, nor is its end.
                (Stalled, 1100, 1160),
                (Healthy, 1100, 1170),
                // Back again, and still there when the 15 minutes are over.
                (Stalled, 1200, 1300),
                (Stalled, 1200, 1944),
                (Stalled, 1200, 1945),
                (Healthy, 1200, 2000),
            ]),
            [
                (1045, Alert::Trouble),
                (1050, Alert::Recovered),
                (1945, Alert::Trouble),
                (2000, Alert::Recovered)
            ]
        );
    }

    #[test]
    fn an_alert_that_fails_is_tried_again_after_the_cooldown_and_not_forever() {
        let next = |status: Option<&Status>, state, now| {
            Status::next(status, "/v", state, (1000, now), RULES)
        };
        let (mut status, _) = next(None, State::Stalled, 1010);
        let mut tried = Vec::new();
        for now in (1010..10_000).step_by(10) {
            let (new, alert) = next(Some(&status), State::Stalled, now);
            status = new;
            if alert.is_some() {
                tried.push(now);
                status.alert_failed();
            }
        }
        assert_eq!(tried, [1050, 1950, 2850]);
        // Its end would be news about something nobody was told.
        assert_eq!(next(Some(&status), State::Healthy, 10_000).1, None);
    }
}
