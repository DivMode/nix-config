use super::*;
use serde_json::Value;

fn feed(progress: &mut Progress, now: u64, lines: &[&str]) {
    for line in lines {
        progress.observe(line, now);
    }
}

/// A window that has seen nothing yet, looking at `now`.
fn view(progress: &mut Progress, now: u64, outcome: Outcome) -> Value {
    progress.settle(outcome, now);
    let mut sent = Progress::NOTHING_SENT;
    progress.view(now, outcome, false, None, &mut sent)
}

fn row<'a>(view: &'a Value, title: &str) -> &'a Value {
    let mut rows = view["rows"].as_array().unwrap().iter();
    rows.find(|row| row["title"] == title).unwrap()
}

fn lines(row: &Value) -> Vec<&str> {
    let lines = row["lines"].as_array().unwrap().iter();
    lines.map(|line| line.as_str().unwrap()).collect()
}

const SYSTEM: &str = "Building your Mac's system";

/// Lines of real `nix build --log-format internal-json` runs (Nix 2.34) that
/// downloaded hello, built sample-tool, and failed to build sample-app.
const DOWNLOAD: [&str; 8] = [
    r#"@nix {"action":"msg","level":3,"msg":"this path will be fetched (30.3 KiB download, 110.4 KiB unpacked):"}"#,
    r#"@nix {"action":"msg","level":3,"msg":"  /nix/store/39d1dayyys20hmc4mzliz43m8gnrj5bc-hello-2.12.3"}"#,
    r#"@nix {"action":"start","id":289283227254791,"level":0,"parent":0,"text":"","type":103}"#,
    r#"@nix {"action":"result","fields":[0,1,0,0],"id":289283227254791,"type":105}"#,
    r#"@nix {"action":"start","fields":["/nix/store/39d1dayyys20hmc4mzliz43m8gnrj5bc-hello-2.12.3","https://cache.nixos.org","local"],"id":289283227254794,"level":3,"parent":289283227254793,"text":"copying path '/nix/store/39d1dayyys20hmc4mzliz43m8gnrj5bc-hello-2.12.3' from 'https://cache.nixos.org'","type":100}"#,
    r#"@nix {"action":"start","fields":["https://cache.nixos.org/nar/1lnb4bfcc0a9wbwfc069ng1s3gvayhi3k8h4qahbjhf64ab6z0w8.nar.zst"],"id":289283227254795,"level":4,"parent":289283227254794,"text":"downloading 'https://cache.nixos.org/nar/1lnb4bfcc0a9wbwfc069ng1s3gvayhi3k8h4qahbjhf64ab6z0w8.nar.zst'","type":101}"#,
    r#"@nix {"action":"result","fields":[0,0,0,0],"id":289283227254795,"type":105}"#,
    r#"@nix {"action":"result","fields":[19131,31063,0,0],"id":289283227254795,"type":105}"#,
];
const DOWNLOADED: [&str; 3] = [
    r#"@nix {"action":"stop","id":289283227254795}"#,
    r#"@nix {"action":"result","fields":[113096,113096,0,0],"id":289283227254794,"type":105}"#,
    r#"@nix {"action":"stop","id":289283227254794}"#,
];
const BUILD: [&str; 5] = [
    r#"@nix {"action":"msg","level":3,"msg":"these 3 derivations will be built:"}"#,
    r#"@nix {"action":"start","id":274031798386702,"level":0,"parent":0,"text":"","type":104}"#,
    r#"@nix {"action":"start","fields":["/nix/store/rk9p2ya6xvhj2kn4vy6mbjv0ymlzbqsr-sample-tool-1.2.0.drv","",1,1],"id":274031798386706,"level":3,"parent":0,"text":"building '/nix/store/rk9p2ya6xvhj2kn4vy6mbjv0ymlzbqsr-sample-tool-1.2.0.drv'","type":105}"#,
    r#"@nix {"action":"result","fields":[1,4,1,0],"id":274031798386702,"type":105}"#,
    r#"@nix {"action":"result","fields":["   Compiling sample v1.2.0"],"id":274031798386706,"type":101}"#,
];
const BUILT: &str = r#"@nix {"action":"stop","id":274031798386706}"#;
const BROKEN: [&str; 6] = [
    r#"@nix {"action":"start","id":285769944006666,"level":0,"parent":0,"text":"","type":104}"#,
    r#"@nix {"action":"start","fields":["/nix/store/4z7xhdzhbzq2p4xnsz9arrvrjn913hxl-sample-app-2.1.drv","",1,1],"id":285769944006670,"level":3,"parent":0,"text":"building '/nix/store/4z7xhdzhbzq2p4xnsz9arrvrjn913hxl-sample-app-2.1.drv'","type":105}"#,
    r#"@nix {"action":"result","fields":["cc: error: no input files"],"id":285769944006670,"type":101}"#,
    r#"@nix {"action":"result","fields":[1,2,0,1],"id":285769944006666,"type":105}"#,
    r#"@nix {"action":"stop","id":285769944006670}"#,
    r#"@nix {"action":"msg","column":null,"file":null,"level":0,"line":null,"msg":"\u001b[31;1merror:\u001b[0m Cannot build '\u001b[35;1m/nix/store/4z7xhdzhbzq2p4xnsz9arrvrjn913hxl-sample-app-2.1.drv\u001b[0m'.\n       Reason: \u001b[31;1mbuilder failed with exit code 1\u001b[0m."}"#,
];

#[test]
fn real_nix_events_read_as_plain_lines_and_say_what_runs_now() {
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup build"]);
    feed(&mut progress, 10, &DOWNLOAD);
    let now = view(&mut progress, 12, Outcome::Running);
    assert_eq!(row(&now, SYSTEM)["now"], "Downloading hello 2.12.3");

    feed(&mut progress, 20, &DOWNLOADED);
    feed(&mut progress, 20, &BUILD);
    let now = view(&mut progress, 62, Outcome::Running);
    assert_eq!(
        row(&now, SYSTEM)["now"],
        "Building sample-tool 1.2.0, 2 of 4"
    );
    assert_eq!(
        now["jobs"][0]["text"],
        "Building sample-tool 1.2.0 for 42 sec"
    );
    assert_eq!(now["jobs"][0]["output"], "Compiling sample v1.2.0");

    feed(&mut progress, 62, &[BUILT]);
    feed(&mut progress, 63, &BROKEN);
    let now = view(&mut progress, 64, Outcome::Failed(5));
    let reason = "Cannot build 'sample-app-2.1.drv'.";
    assert_eq!(
        lines(row(&now, SYSTEM)),
        [
            "This package will be fetched (30.3 KiB download, 110.4 KiB unpacked)",
            "Downloaded hello 2.12.3",
            "These 3 packages will be built",
            "Built sample-tool 1.2.0 (42 sec)",
            "Could not build sample-app 2.1",
            &format!("error: {reason}"),
            "Reason: builder failed with exit code 1.",
        ]
    );
    assert_eq!(row(&now, SYSTEM)["now"], reason);
}

#[test]
fn a_stalled_download_is_not_activity() {
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup build"]);
    feed(&mut progress, 10, &DOWNLOAD);
    for now in 11..=250 {
        // Nix repeats both of these for as long as nothing moves.
        feed(&mut progress, now, &DOWNLOAD[7..]);
        feed(
            &mut progress,
            now,
            &[r#"@nix {"action":"result","fields":[101,31063],"id":289283227254789,"type":106}"#],
        );
    }
    assert_eq!(
        view(&mut progress, 250, Outcome::Running)["activity"],
        "Quiet for 4 min, still downloading hello 2.12.3"
    );
}

#[test]
fn steps_follow_the_log_and_never_claim_more_than_happened() {
    let mut reader = Reader::default();
    reader.progress.begin(100);
    reader
        .drain(&mut &b"@setup tools\nDone.\n@setup sec"[..], 130)
        .unwrap();
    let now = view(&mut reader.progress, 131, Outcome::Running);
    assert_eq!(row(&now, "Getting ready")["state"], "done");
    assert_eq!(row(&now, "Getting ready")["time"], "30 sec");
    assert_eq!(
        (&now["current"], &now["kicker"]),
        (&1.into(), &"Step 2 of 11".into())
    );
    assert_eq!(row(&now, "Setup files")["state"], "waiting");

    // The log cannot end setup. Only root's private state can.
    reader
        .drain(
            &mut &b"rets\n@setup done\n@setup xcode\n@setup final\n"[..],
            140,
        )
        .unwrap();
    let now = view(&mut reader.progress, 141, Outcome::Running);
    assert_eq!(
        (&now["current"], &now["title"]),
        (&10.into(), &"Setting up your Mac".into())
    );

    let now = view(&mut reader.progress, 150, Outcome::Done);
    assert_eq!(
        (&now["title"], &now["open"]),
        (&"Your Mac is ready".into(), &Value::Null)
    );
    assert_eq!(row(&now, "Cloudflare app")["state"], "skipped");
    assert_eq!(row(&now, "Your settings and Xcode")["state"], "later");
    assert_eq!(now["note"], "Everything except Xcode is set up.");
    feed(&mut reader.progress, 151, &["@setup xcode-ready"]);
    let now = view(&mut reader.progress, 152, Outcome::Done);
    assert_eq!(row(&now, "Your settings and Xcode")["state"], "done");
}

#[test]
fn a_failure_blames_the_step_and_command_that_ran_not_homebrew() {
    // `brew bundle --verbose`, as Homebrew's bundle/installer.rb prints it.
    let homebrew = [
        "@setup apps",
        "Homebrew bundle (unattended)...",
        "Using example-tap",
        "Installing google-chrome",
        "Installing linearmouse",
        "Fetching downloads for: google-chrome and linearmouse",
        "==> Installing Cask google-chrome",
        "🍺  google-chrome was successfully installed!",
        "==> Installing Cask linearmouse",
        "Error: linearmouse: a warning Homebrew carried on after",
    ];
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &homebrew);
    let now = view(&mut progress, 1, Outcome::Running);
    assert_eq!(row(&now, "Apps")["now"], "Installing Linearmouse, 2 of 2");

    // The final rebuild runs Homebrew again.
    feed(
        &mut progress,
        2,
        &["@setup xcode", "@setup xcode-ready", "@setup final"],
    );
    feed(&mut progress, 3, &homebrew);
    feed(
        &mut progress,
        4,
        &[
            "@setup xcode",
            "@setup failed sudo -n visudo -c",
            "@setup failed as_user /bin/bash setup-mac.sh",
        ],
    );
    let now = view(&mut progress, 5, Outcome::Failed(20));
    assert_eq!(row(&now, "Your settings and Xcode")["state"], "done");
    assert_eq!(row(&now, "Final checks")["state"], "failed");
    assert_eq!(
        now["note"],
        "This command failed: sudo -n visudo -c. Trying again in 0:20."
    );
}

#[test]
fn a_step_that_keeps_failing_ends_in_plain_words_until_setup_gets_past_it() {
    // The next launchd tick after a failure, not a whole interval after it.
    let failed = Attempt::parse("501 80 100 failed 77", 230, 235, 120).unwrap();
    assert_eq!(failed.outcome, Outcome::Failed(105));
    assert!(Attempt::parse("501 80 100 failed 77", 230, 500, 120).is_none());

    let mut progress = Progress::default();
    let mut attempt = |start: u64, lines: &[&str], outcome| {
        progress.begin(start);
        feed(&mut progress, start, lines);
        view(&mut progress, start + 5, outcome)
    };
    let network = ["@setup tools", "ERROR: Waiting for network."];
    let broken = [
        "@setup tools",
        "@setup final",
        "ERROR: The settings file is damaged.",
    ];
    // A different failure in between starts the count again.
    for lines in [&network[..], &broken, &broken] {
        let now = attempt(0, lines, Outcome::Failed(65));
        assert_eq!(now["title"], "Setup stopped");
    }
    let now = attempt(30, &broken, Outcome::Failed(65));
    assert_eq!(now["title"], "Setup can't fix this by itself");
    assert_eq!(
        now["note"],
        "The settings file is damaged. \"Final checks\" has failed 3 times in a row. Trying \
         again in 1:05."
    );
    // The next try neither hides the reason nor takes the Mac away again.
    let now = attempt(60, &network[..1], Outcome::Running);
    assert_eq!(now["title"], "Setup can't fix this by itself");
    assert_eq!((&now["open"], &now["locked"]), (&10.into(), &false.into()));
    let failing = row(&now, "Final checks");
    assert_eq!(failing["now"], "The settings file is damaged.");
    // What every try printed is still there to read.
    assert_eq!(lines(failing).len(), 5);

    // Another step fails instead: setup did get further, or somewhere else.
    let now = attempt(90, &network, Outcome::Failed(20));
    assert_eq!(now["title"], "Setup stopped");
    let now = attempt(120, &broken[..2], Outcome::Running);
    assert_eq!(
        (&now["title"], &now["locked"]),
        (&"Setting up your Mac".into(), &true.into())
    );
}

#[test]
fn the_mac_is_locked_only_while_setup_moves() {
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup build"]);
    feed(&mut progress, 10, &BUILD);
    let mut locked = |now, outcome, processes: Option<&[Running]>| {
        progress.settle(outcome, now);
        let mut sent = Progress::NOTHING_SENT;
        let view = progress.view(now, outcome, false, processes, &mut sent);
        (
            view["locked"] == true,
            view["title"].as_str().unwrap().to_owned(),
        )
    };
    let words = |locked: bool, title: &str| (locked, title.to_owned());
    assert_eq!(
        locked(309, Outcome::Running, None),
        words(true, "Setting up your Mac")
    );
    assert_eq!(
        locked(310, Outcome::Running, None),
        words(false, "Setup may be stuck")
    );
    // Setup's own process is gone, whatever its state file says.
    assert_eq!(
        locked(20, Outcome::Running, Some(&[])),
        words(false, "Setup stopped")
    );
    assert_eq!(
        locked(20, Outcome::Failed(9), None),
        words(false, "Setup stopped")
    );
    assert_eq!(
        locked(20, Outcome::Done, None),
        words(false, "Your Mac is ready")
    );
}

#[test]
fn quiet_names_what_setup_waits_for() {
    // `ps -axo pid=,ppid=,etime=,comm=`, with an unrelated program between.
    let ps = "    1     0 01-02:03:04 /sbin/launchd
  700     1    05:00 /bin/bash
  701   700    04:59 /usr/bin/sudo
  702   701    04:00 /usr/sbin/softwareupdate
  703     1    09:00 /usr/bin/other
  704   700    00:01 tee
";
    let found = working(ps, 700);
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup tools"]);
    let mut sent = Progress::NOTHING_SENT;
    let now = progress.view(240, Outcome::Running, false, Some(&found), &mut sent);
    assert_eq!(
        now["activity"],
        "Quiet for 4 min, still running softwareupdate"
    );
    assert_eq!(now["jobs"][0]["text"], "Running softwareupdate for 4 min");
    assert_eq!(now["jobs"][1]["text"], "Running tee for 1 sec");
    assert!(working(ps, 999).is_empty());
}

#[test]
fn late_apple_settings_keep_the_same_attempt_running() {
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup waiting"]);
    let now = view(&mut progress, 59, Outcome::Running);
    assert_eq!(now["title"], "Waiting for Apple");
    assert!(!now["note"].as_str().unwrap().contains("list"));
    let now = view(&mut progress, 60, Outcome::Running);
    assert!(now["note"]
        .as_str()
        .unwrap()
        .contains("\"nix-config travel-mac\" list"));
    assert_eq!(
        (&now["activity"], &now["current"]),
        (&"Waiting for 1 min".into(), &0.into())
    );
    feed(&mut progress, 61, &["@setup preparing"]);
    let now = view(&mut progress, 62, Outcome::Running);
    assert_eq!(
        (&now["title"], &now["kicker"]),
        (&"Setting up your Mac".into(), &"Step 1 of 11".into())
    );
}

#[test]
fn a_renamed_or_emptied_log_keeps_the_window_going() {
    let dir = std::env::temp_dir().join(format!("setup-window-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (log, renamed) = (dir.join("log"), dir.join("log.0"));
    let attempt = |offset, started| Attempt {
        uid: 501,
        offset,
        started,
        outcome: Outcome::Running,
        setup: 1,
    };
    let apps = |reader: &mut Reader| {
        let now = view(&mut reader.progress, 9, Outcome::Running);
        let apps = lines(row(&now, "Apps")).join(",");
        (now["current"].as_u64().unwrap(), apps)
    };
    let mut reader = Reader::default();
    fs::write(&log, "an older attempt\n@setup apps\none\n").unwrap();
    let first = attempt(17, 1);
    reader.follow(&log, &first, 1).unwrap();
    assert_eq!(apps(&mut reader), (8, "one".into()));

    // newsyslog renames it, and the running attempt writes on to that file.
    fs::rename(&log, &renamed).unwrap();
    fs::write(&log, "turned over\n").unwrap();
    let mut old = fs::OpenOptions::new().append(true).open(&renamed).unwrap();
    old.write_all(b"two\n").unwrap();
    reader.follow(&log, &first, 2).unwrap();
    assert_eq!(apps(&mut reader), (8, "one,two".into()));
    // A reader that starts only now finds the attempt as well.
    let mut late = Reader::default();
    late.follow(&log, &first, 2).unwrap();
    assert_eq!(apps(&mut late), (8, "one,two".into()));

    // Emptied in place, below what was read.
    fs::write(&renamed, "three\n").unwrap();
    reader.follow(&log, &first, 3).unwrap();
    assert_eq!(apps(&mut reader), (8, "one,two,three".into()));

    // The next attempt writes to the new file. A saved offset past its end
    // reads what is there.
    fs::write(&log, "@setup apps\nfour\n").unwrap();
    reader.follow(&log, &attempt(9999, 4), 4).unwrap();
    assert_eq!(apps(&mut reader), (8, "one,two,three,Try 2,four".into()));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_huge_log_stays_small_and_each_line_is_sent_once() {
    let mut reader = Reader::default();
    reader.progress.begin(0);
    let kept = progress::LINES;
    let mut log = vec![b'x'; 1 << 20];
    log.extend_from_slice(b" ends the line nobody can read\n");
    for line in 0..kept + 10 {
        log.extend_from_slice(format!("line {line}\n").as_bytes());
    }
    reader.drain(&mut log.as_slice(), 1).unwrap();
    let mut sent = Progress::NOTHING_SENT;
    let mut next = |reader: &Reader| {
        let view = reader
            .progress
            .view(2, Outcome::Running, false, None, &mut sent);
        row(&view, "Getting ready").clone()
    };
    let all = next(&reader);
    assert_eq!((&all["first"], lines(&all).len()), (&10.into(), kept));
    assert_eq!(
        (lines(&all)[0], lines(&all)[kept - 1]),
        ("line 10", "line 5009")
    );
    assert!(lines(&next(&reader)).is_empty());
    reader.drain(&mut &b"one more\n"[..], 3).unwrap();
    assert_eq!(lines(&next(&reader)), ["one more"]);
}
