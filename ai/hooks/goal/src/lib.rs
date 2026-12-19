//! Policies shared by the managed Stop handlers and the goal CLI.

use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

pub mod local_work;
pub mod policy;

/// The supervisor forwards a decision only as one atomic pipe write (macOS
/// PIPE_BUF is 512 bytes), so the whole JSON line must stay under it.
pub const MAX_OUTPUT: usize = 500;

/// Shorten to at most `limit` characters on one line.
pub fn clip(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    text.chars().take(limit.saturating_sub(1)).collect::<String>().trim_end().to_string() + "…"
}

pub fn forwarded_len(line: &str) -> usize {
    // Measure the line as the supervisor forwards it: Python's json.dumps
    // writes each non-ASCII character as \uXXXX (a surrogate pair above
    // U+FFFF), so an em dash costs 6 bytes there, not 3.
    line.chars().map(|c| if c.is_ascii() { 1 } else { 6 * c.len_utf16() }).sum()
}

/// The supervisor allows four seconds, including process startup and output.
/// Bound the entire decision, even a blocked read or a stalled Git child.
/// The last report stands on timeout. The supervisor reaps descendants.
pub fn stop_decision(check: impl FnOnce(&Sender<Option<String>>) -> Option<String> + Send + 'static) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let decision = check(&send);
        let _ = send.send(decision);
    });
    let mut decision = None;
    while let Ok(update) = receive.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        decision = update;
    }
    decision
}
