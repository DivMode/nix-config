//! Read-only registration evidence from T3 0.1.16's current and previous trace.

use serde_json::Value;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const FILE_LIMIT: u64 = 12 * 1024 * 1024;
const LINE_LIMIT: u64 = 2 * 1024 * 1024;
const UNREADABLE: &str = "cannot read the workflow trace";
const MALFORMED: &str = "malformed workflow trace evidence";

fn open(path: &Path) -> io::Result<File> {
    if !path.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    File::open(path)
}

pub(super) fn check(
    logs: &Path,
    directory: &Path,
    since_ns: u64,
    now_ns: u64,
) -> Result<(), &'static str> {
    let path = logs.join("server.trace.ndjson");
    let current = open(&path).map_err(|_| UNREADABLE)?;
    let previous = match open(&logs.join("server.trace.ndjson.1")) {
        Ok(file) => Some(file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return Err(UNREADABLE),
    };
    let files = previous.iter().chain([&current]).map(BufReader::new);
    verify(
        files,
        directory.to_str().ok_or(MALFORMED)?,
        since_ns,
        now_ns,
    )?;

    // Rotation between the two opens could otherwise hide a later load error.
    let read = current.metadata().map_err(|_| UNREADABLE)?;
    let live = path.symlink_metadata().map_err(|_| UNREADABLE)?;
    if (read.dev(), read.ino()) != (live.dev(), live.ino()) {
        return Err("workflow trace rotated during the check");
    }
    Ok(())
}

fn nanos(value: &Value) -> Result<u64, &'static str> {
    let s = value.as_str().ok_or(MALFORMED)?;
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(MALFORMED);
    }
    s.parse().map_err(|_| MALFORMED)
}

fn verify(
    files: impl IntoIterator<Item = impl BufRead>,
    directory: &str,
    since_ns: u64,
    now_ns: u64,
) -> Result<(), &'static str> {
    let mut registered = None;
    let mut failed = None;
    let mut line = Vec::new();
    for file in files {
        let mut input = file.take(FILE_LIMIT + 1);
        loop {
            line.clear();
            let n = input
                .by_ref()
                .take(LINE_LIMIT)
                .read_until(b'\n', &mut line)
                .map_err(|_| UNREADABLE)?;
            if n == 0 {
                break;
            }
            if input.limit() == 0 || !line.ends_with(b"\n") {
                return Err("incomplete or oversized workflow trace");
            }
            let span: Value = serde_json::from_slice(&line).map_err(|_| MALFORMED)?;
            let boot = match span["name"].as_str() {
                Some("WorkflowRuntime.boot") => true,
                Some("WorkflowRuntime.reload") => false,
                _ => continue,
            };
            let start = nanos(&span["startTimeUnixNano"])?;
            if start < since_ns {
                continue;
            }
            let end = nanos(&span["endTimeUnixNano"])?;
            if !(start..=now_ns).contains(&end) {
                return Err(MALFORMED);
            }
            match outcome(&span, boot, directory, start, end)? {
                Outcome::Registered => registered = registered.max(Some(end)),
                Outcome::Failed => failed = failed.max(Some(end)),
                Outcome::Unchanged => {}
            }
        }
    }
    // A reload reporting a definition error can finish after its nested boot.
    // Only a strictly later full boot can supersede that failure.
    if registered > failed {
        Ok(())
    } else {
        Err("no complete current workflow registration after the last failure")
    }
}

enum Outcome {
    Registered,
    Failed,
    Unchanged,
}

fn outcome(
    span: &Value,
    boot: bool,
    directory: &str,
    start: u64,
    end: u64,
) -> Result<Outcome, &'static str> {
    if span["exit"]["_tag"] != "Success" {
        return Ok(Outcome::Failed);
    }
    let mut result = if boot {
        Outcome::Failed
    } else {
        Outcome::Unchanged
    };
    for event in span["events"].as_array().ok_or(MALFORMED)? {
        if !(start..=end).contains(&nanos(&event["timeUnixNano"])?) {
            return Err(MALFORMED);
        }
        let message: Value = serde_json::from_str(event["name"].as_str().ok_or(MALFORMED)?)
            .map_err(|_| MALFORMED)?;
        match message[0].as_str().ok_or(MALFORMED)? {
            "A workflow definitions file was not loaded" => return Ok(Outcome::Failed),
            "Workflows registered" => {
                if message.as_array().is_none_or(|parts| parts.len() != 2) {
                    return Err(MALFORMED);
                }
                let details = &message[1];
                let ids = details["workflows"].as_array().ok_or(MALFORMED)?;
                if !boot
                    || matches!(result, Outcome::Registered)
                    || details["directory"] != directory
                    || ids.len() != 2
                    || !ids.iter().any(|id| id == "gate-evidence@1")
                    || !ids.iter().any(|id| id == "gate-history@1")
                {
                    return Ok(Outcome::Failed);
                }
                result = Outcome::Registered;
            }
            _ => {}
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DIR: &str = "/fixture/.t3/workflows";
    const IDS: [&str; 2] = ["gate-history@1", "gate-evidence@1"];
    const START: u64 = 1_800_000_000_000_000_000;

    fn registration(directory: &str, workflows: &[&str]) -> Value {
        let message =
            json!(["Workflows registered", { "directory": directory, "workflows": workflows }]);
        json!({ "timeUnixNano": START.to_string(), "name": message.to_string() })
    }

    fn boot(end: u64) -> Value {
        json!({
            "name": "WorkflowRuntime.boot", "exit": { "_tag": "Success" },
            "startTimeUnixNano": START.to_string(), "endTimeUnixNano": end.to_string(),
            "events": [registration(DIR, &IDS)]
        })
    }

    #[test]
    fn requires_complete_evidence_inside_the_process_lifetime() {
        let line = format!("{}\n", boot(START + 1));
        let trace = [line.as_bytes()];
        assert_eq!(verify(trace, DIR, START, START + 1), Ok(()));
        assert!(verify(trace, DIR, START + 1, START + 2).is_err());
        assert!(verify(trace, DIR, START, START).is_err());
        let mut inconsistent = boot(START + 1);
        inconsistent["events"][0]["timeUnixNano"] = json!((START - 1).to_string());
        let trace = format!("{inconsistent}\n");
        assert!(verify([trace.as_bytes()], DIR, START, START + 1).is_err());
        let truncated = format!("{line}{{\"name\":\"WorkflowRuntime.reload\"");
        assert!(verify([truncated.as_bytes()], DIR, START, START + 2).is_err());
    }

    #[test]
    fn a_later_bad_boot_invalidates_previous_success() {
        let good = boot(START);
        let mut later = boot(START + 1);
        for events in [
            json!([]),
            json!([registration("/other/.t3/workflows", &IDS)]),
            json!([registration(DIR, &IDS[..1])]),
            json!([registration(DIR, &[IDS[0], IDS[0]])]),
            json!([registration(DIR, &[IDS[0], IDS[1], "extra@1"])]),
            json!([registration(DIR, &IDS), registration(DIR, &IDS)]),
            json!([{ "timeUnixNano": START.to_string(), "name": "[" }]),
        ] {
            later["events"] = events;
            let trace = format!("{good}\n{later}\n");
            assert!(verify([trace.as_bytes()], DIR, START, START + 1).is_err());
        }
        later = boot(START + 1);
        later["exit"]["_tag"] = json!("Failure");
        let trace = format!("{good}\n{later}\n");
        assert!(verify([trace.as_bytes()], DIR, START, START + 1).is_err());
    }

    #[test]
    fn load_error_wins_until_a_strictly_later_full_boot_across_rotations() {
        let mut reload = boot(START + 2);
        reload["name"] = json!("WorkflowRuntime.reload");
        let only_reload = format!("{reload}\n");
        assert!(verify([only_reload.as_bytes()], DIR, START, START + 3).is_err());
        reload["events"] = json!([]);
        let old = format!("{}\n", boot(START + 1));
        let current = format!("{reload}\n");
        let files = [old.as_bytes(), current.as_bytes()];
        assert_eq!(verify(files, DIR, START, START + 3), Ok(()));

        let warning = json!(["A workflow definitions file was not loaded", {}]);
        reload["events"] =
            json!([{ "timeUnixNano": START.to_string(), "name": warning.to_string() }]);
        let failed = format!("{reload}\n");
        for offset in [1, 2, 3] {
            let other = format!("{}\n", boot(START + offset));
            let files = [failed.as_bytes(), other.as_bytes()];
            assert_eq!(verify(files, DIR, START, START + 3).is_ok(), offset == 3);
        }
    }
}
