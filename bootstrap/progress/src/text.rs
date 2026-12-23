//! Small text helpers shared by the log translators.

/// The longest line the window shows. Nothing a person reads is longer.
const LINE: usize = 400;

/// "42 sec", "12 min", "1 h 5 min"
pub fn span(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds} sec"),
        60..=3599 => format!("{} min", seconds / 60),
        _ => format!("{} h {} min", seconds / 3600, seconds / 60 % 60),
    }
}

pub fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// One readable line: no colours or control characters, no store hashes.
pub fn tidy(line: &str) -> String {
    // A tool that redraws its line separates the versions with "\r".
    let line = line.trim_end().rsplit('\r').next().unwrap_or_default();
    let mut text = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => {
                match chars.next() {
                    // A colour sequence ends at its first letter.
                    Some('[') => _ = chars.by_ref().find(|c| ('@'..='~').contains(c)),
                    // cargo ends its colours with "\x1b(B" too, one letter more.
                    Some('(') => _ = chars.next(),
                    _ => {}
                }
            }
            '\t' => text.push(' '),
            c if c.is_control() => {}
            c => text.push(c),
        }
    }
    const STORE: &str = "/nix/store/";
    const HASH: usize = 32;
    let mut from = 0;
    while let Some(at) = text[from..].find(STORE).map(|at| at + from) {
        let dash = at + STORE.len() + HASH;
        if text.as_bytes().get(dash) == Some(&b'-') {
            text.replace_range(at..=dash, "");
            from = at;
        } else {
            from = at + STORE.len();
        }
    }
    let text = text.trim();
    match text.char_indices().nth(LINE) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}
