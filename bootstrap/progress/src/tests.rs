use super::*;

#[test]
fn interleaved_nix_activities_report_measurements_only() {
    let mut progress = Progress::default();
    progress.observe("@setup build");
    progress.observe(
        r#"@nix {"action":"start","type":105,"id":42,"fields":["/nix/store/private-name.drv"]}"#,
    );
    let view = progress.commands(false, 0, Outcome::Running).join("\n");
    assert!(view.contains("Builds started 1"));
    assert!(!view.contains("private-name"));

    for line in [
        r#"@nix {"action":"start","type":103,"id":1}"#,
        r#"@nix {"action":"start","type":104,"id":2}"#,
        r#"@nix {"action":"start","type":101,"id":3,"text":"private URL"}"#,
        r#"@nix {"action":"result","type":105,"id":3,"fields":[524288,1048576,0,0]}"#,
        r#"@nix {"action":"result","type":105,"id":2,"fields":[3,9,2,1]}"#,
        r#"@nix {"action":"result","type":105,"id":1,"fields":[12,20,0,0]}"#,
        r#"@nix {"action":"result","type":105,"id":3,"fields":[1048576,1048576,0,0]}"#,
        r#"@nix {"action":"stop","id":3}"#,
        r#"@nix {"action":"result","type":105,"id":1,"fields":[99,"bad"]}"#,
        r#"@nix {"action":"msg","msg":"private\nbutton1: enable"}"#,
        "@nix {",
    ] {
        progress.observe(line);
    }
    let view = progress.commands(false, 11, Outcome::Running).join("\n");
    for text in [
        "Paths 12/20",
        "Builds 3/9 +2 running (1 failed)",
        "1.0 MiB",
        "Last activity 11 s ago",
    ] {
        assert!(view.contains(text), "{view}");
    }
    assert!(!view.contains("private") && !view.contains("button1"));
}

#[test]
fn partial_log_lines_and_cask_output_cannot_inject_commands_or_finish_setup() {
    let mut reader = Reader::default();
    reader.drain(&mut &b"@setup ap"[..]).unwrap();
    reader
        .drain(&mut &b"ps\n==> Installing Cask private-token\nbutton1: enable\n@setup done\n"[..])
        .unwrap();
    let view = reader
        .progress
        .commands(false, 0, Outcome::Running)
        .join("\n");
    assert!(view.contains("Installing app 1"));
    assert!(!view.contains("private-token") && !view.contains("button1"));
}

#[test]
fn connect_via_fallback_does_not_confirm_warp_enrollment() {
    let mut progress = Progress::default();
    progress.observe("@setup enrollment");
    progress.observe("@setup secrets");
    let view = progress.commands(false, 0, Outcome::Done);
    let rows: Vec<_> = progress::titles().zip(view.iter()).collect();
    assert!(rows
        .iter()
        .any(|(name, row)| *name == "Connect enrollment" && row.contains("success")));
    assert!(rows
        .iter()
        .any(|(name, row)| *name == "Cloudflare WARP" && row.contains("pending")));
    progress.warp_delivered = true;
    let view = progress.commands(false, 0, Outcome::Done);
    assert!(view[4].contains("pending, statustext: Delivered"));
}

#[test]
fn xcode_delivery_alone_is_not_readiness_and_never_blocks_completion() {
    let mut progress = Progress::default();
    progress.observe("@setup xcode");
    let view = progress.commands(false, 0, Outcome::Done).join("\n");
    assert!(view.contains("index: 8, status: pending, statustext: Waiting"));
    assert!(view.contains("progress: 8\nprogresstext: Your Mac is ready"));
    assert!(view.ends_with("button1text: Done\nbutton1: enable"));
    assert!(progress.commands(true, 0, Outcome::Running)[8].contains("Delivered"));
    progress.observe("@setup xcode-ready");
    progress.observe("@setup final");
    progress.observe("@setup apps");
    let view = progress.commands(true, 0, Outcome::Running);
    assert!(view[8].contains("Ready") && view[9].contains("Working"));
}

#[test]
fn late_apple_settings_keep_the_same_attempt_running() {
    let mut reader = Reader::default();
    reader.drain(&mut &b"@setup waiting\n"[..]).unwrap();
    let body = r#"Apple is still sending this Mac's setup settings from the "nix-config travel-mac" list in Apple Business. This normally takes a few minutes. Setup continues by itself as soon as they arrive."#;
    let hint = r#"If it says "Waiting for Apple" for more than a minute, check that the Mac is on the "nix-config travel-mac" list (step 10)."#;
    for (seconds, expected) in [(59, body.to_owned()), (60, format!("{body}<br>{hint}"))] {
        let commands = reader.progress.commands(false, seconds, Outcome::Running);
        assert!(commands.contains(&"title: Waiting for Apple".to_owned()));
        assert!(commands.contains(&format!("message: {expected}")));
        assert!(commands.contains(&"progress: 0".to_owned()));
        let view = commands.join("\n");
        assert!(!view.contains("Retry") && !view.contains("fail") && !view.contains("Error"));
    }
    reader.drain(&mut &b"@setup preparing\n"[..]).unwrap();
    let view = reader
        .progress
        .commands(false, 0, Outcome::Running)
        .join("\n");
    assert!(view.contains("title: Setup Your Mac") && view.contains("Preparing setup"));
    assert!(!view.contains("Waiting for Apple") && !view.contains(hint));
    reader.drain(&mut &b"@setup tools\n"[..]).unwrap();
    assert!(reader.progress.commands(false, 0, Outcome::Running)[0].contains("Working"));
}

#[test]
fn failure_after_a_skipped_tick_counts_down_and_the_next_attempt_resets() {
    let failed = Attempt::parse("501 80 100 running", 100, 100, 120).unwrap();
    assert!(failed.outcome == Outcome::Running);
    let failed = Attempt::parse("501 80 100 failed", 230, 235, 120).unwrap();
    let view = Progress::default()
        .commands(false, 0, failed.outcome)
        .join("\n");
    assert!(view.contains("Error during Preparing setup · Retrying in 105 s"));
    assert!(!view.contains("button1"));
    let mut progress = Progress::default();
    progress.observe("ERROR: Waiting for device settings.");
    let view = progress.commands(false, 0, failed.outcome).join("\n");
    assert!(view.contains("Waiting for Apple to deliver setup settings · Retrying in 105 s"));
    let retry = Attempt::parse("501 200 340 running", 340, 341, 120).unwrap();
    assert_ne!(retry.offset, failed.offset);
    assert!(retry.outcome == Outcome::Running);
    assert!(Attempt::parse("501 80 100 failed", 230, 500, 120).is_none());
}
