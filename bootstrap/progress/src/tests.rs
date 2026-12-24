use super::*;
use serde_json::{json, Value};

fn feed(progress: &mut Progress, now: u64, lines: &[&str]) {
    for line in lines {
        progress.observe(line, now);
    }
}

/// A window that has seen nothing yet, looking at `now`.
fn view(progress: &mut Progress, now: u64, outcome: Outcome) -> Value {
    progress.settle(outcome, u64::MAX, now);
    let mut sent = Progress::NOTHING_SENT;
    progress.view(now, outcome, "coming", None, &mut sent)
}

fn row<'a>(view: &'a Value, id: &str) -> &'a Value {
    let mut rows = view["rows"].as_array().unwrap().iter();
    rows.find(|row| row["id"] == id).unwrap()
}

fn lines(row: &Value) -> Vec<&str> {
    let lines = row["lines"].as_array().unwrap().iter();
    lines.map(|line| line.as_str().unwrap()).collect()
}

/// Lines of real `nix build --log-format internal-json` runs (Nix 2.34) that
/// downloaded hello, built sample-tool, and failed to build sample-app.
const DOWNLOAD: [&str; 9] = [
    r#"@nix {"action":"msg","column":0,"file":"«none»:0","level":1,"line":0,"msg":"\u001b[35;1mevaluation warning:\u001b[0m sample is not there.\n                    Clone it and rebuild.","raw_msg":"sample is not there.\nClone it and rebuild."}"#,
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
    r#"@nix {"action":"result","fields":["\u001b[32m   Compiling\u001b(B\u001b[m sample v1.2.0"],"id":274031798386706,"type":101}"#,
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
    assert_eq!(row(&now, "build")["now"], "Downloading hello 2.12.3");

    feed(&mut progress, 20, &DOWNLOADED);
    feed(&mut progress, 20, &BUILD);
    let now = view(&mut progress, 62, Outcome::Running);
    assert_eq!(
        row(&now, "build")["now"],
        "Building sample-tool 1.2.0, 2 of 4"
    );
    assert_eq!(
        now["jobs"],
        json!([{
            "label": "Building sample-tool 1.2.0",
            "seconds": 42,
            "output": "Compiling sample v1.2.0",
        }])
    );

    feed(&mut progress, 62, &[BUILT]);
    feed(&mut progress, 63, &BROKEN);
    let now = view(&mut progress, 64, Outcome::Failed(5));
    let reason = "Cannot build 'sample-app-2.1.drv'.";
    assert_eq!(
        lines(row(&now, "build")),
        [
            "This package will be fetched (30.3 KiB download, 110.4 KiB unpacked)",
            "Downloaded hello 2.12.3",
            "These 3 packages will be prepared",
            "Built sample-tool 1.2.0 (42 sec)",
            "Could not build sample-app 2.1",
            &format!("error: {reason}"),
            "Reason: builder failed with exit code 1.",
        ]
    );
    assert_eq!(now["failure"]["problem"], reason);
}

/// Nix has one event for both. Only the .drv tells them apart.
#[test]
fn a_build_that_only_fetches_a_file_is_a_download() {
    let drv = std::env::temp_dir().join(format!("client-{}.drv", std::process::id()));
    let line = format!("building '{}'...", drv.display());
    fs::write(&drv, r#"Derive([("out","/nix/store/x","","")],[],"#).unwrap();
    assert!(nix::plain(&line).unwrap().starts_with("Building "));
    fs::write(&drv, r#"Derive([("out","/nix/store/x","sha256","6e5a")],[],"#).unwrap();
    assert!(nix::plain(&line).unwrap().starts_with("Downloading "));

    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup build"]);
    for event in [
        json!({"action": "start", "id": 1, "level": 0, "type": 104}),
        json!({"action": "start", "fields": [drv], "id": 2, "level": 3, "type": 105}),
        json!({"action": "stop", "id": 2}),
        json!({"action": "start", "fields": [drv], "id": 3, "level": 3, "type": 105}),
        json!({"action": "result", "fields": [1, 2, 0, 1], "id": 1, "type": 105}),
        json!({"action": "stop", "id": 3}),
    ] {
        feed(&mut progress, 0, &[&format!("@nix {event}")]);
    }
    fs::remove_file(&drv).unwrap();
    let now = view(&mut progress, 0, Outcome::Running);
    let said = lines(row(&now, "build"));
    assert!(said[0].starts_with("Downloaded "), "{said:?}");
    assert!(said[1].starts_with("Could not download "), "{said:?}");
}

#[test]
fn a_stalled_download_is_not_activity() {
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup build"]);
    feed(&mut progress, 10, &DOWNLOAD);
    for now in 11..=250 {
        // Nix repeats both of these for as long as nothing moves.
        feed(&mut progress, now, &DOWNLOAD[8..]);
        feed(
            &mut progress,
            now,
            &[r#"@nix {"action":"result","fields":[101,31063],"id":289283227254789,"type":106}"#],
        );
    }
    let now = view(&mut progress, 250, Outcome::Running);
    assert_eq!(
        (&now["idle"], &now["still"]),
        (&240.into(), &"Downloading hello 2.12.3".into())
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
    assert_eq!(row(&now, "preparing")["state"], "done");
    assert_eq!(row(&now, "preparing")["seconds"], 30);
    assert_eq!((&now["step"], &now["total"]), (&1.into(), &31.into()));
    assert_eq!(row(&now, "clone")["state"], "waiting");

    // The log cannot end setup. Only root's private state can.
    reader
        .drain(
            &mut &b"rets\n@setup done\n@setup settings\n@setup final\n"[..],
            140,
        )
        .unwrap();
    let now = view(&mut reader.progress, 141, Outcome::Running);
    assert_eq!(
        (&now["open"], &now["phase"]),
        (&11.into(), &"running".into())
    );

    let now = view(&mut reader.progress, 150, Outcome::Done);
    assert_eq!(
        (&now["open"], &now["phase"]),
        (&Value::Null, &"done".into())
    );
    assert_eq!(row(&now, "network")["state"], "skipped");
    assert_eq!(row(&now, "settings")["state"], "done");
}

#[test]
fn a_retry_adds_to_the_time_a_step_has_taken() {
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 40, &["@setup tools"]);
    feed(&mut progress, 100, &["@setup secrets"]);
    let now = view(&mut progress, 136, Outcome::Failed(24));
    assert_eq!(row(&now, "secrets")["seconds"], 36);

    // The next try passes what is already there within a second.
    progress.begin(160);
    feed(&mut progress, 161, &["@setup tools"]);
    let now = view(&mut progress, 161, Outcome::Running);
    assert_eq!(row(&now, "secrets")["seconds"], Value::Null);
    feed(&mut progress, 162, &["@setup secrets"]);
    feed(&mut progress, 163, &["@setup build"]);
    let now = view(&mut progress, 170, Outcome::Running);
    let seconds = |id| row(&now, id)["seconds"].clone();
    assert_eq!(seconds("preparing"), 41);
    assert_eq!(seconds("tools"), 61);
    assert_eq!(seconds("secrets"), 37);
    assert_eq!(seconds("build"), 7);
    // Not the 24 seconds between the two tries.
    assert_eq!(now["total"], 146);

    // Killed without a recorded end. The reader saw the next try's first line
    // before it learned that a new one had begun.
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 10, &["==> First setup"]);
    feed(&mut progress, 55, &["==> First setup"]);
    progress.begin(40);
    let now = view(&mut progress, 56, Outcome::Running);
    assert_eq!(row(&now, "preparing")["seconds"], now["total"]);
}

#[test]
fn a_window_opened_at_the_login_knows_what_happened_before_it() {
    let log = b"@setup try 1000
@setup preparing
@setup at 1010
@setup tools
@setup at 1070
ERROR: Waiting for network.
@setup at 1071
@setup failed exit 1
@setup try 1100
@setup preparing
@setup at 1101
@setup tools
Downloading Command Line Tools@setup at 1103
@setup at 1105
@setup build
@setup at 1705
@setup paused
";
    // Somebody logs in the next morning.
    let login = 50_000;
    let mut reader = Reader::default();
    reader.drain(&mut &log[..], login).unwrap();
    let now = view(&mut reader.progress, login, Outcome::Running);
    let seconds = |now: &Value| {
        ["preparing", "tools", "build", "network"].map(|id| row(now, id)["seconds"].clone())
    };
    let before = [json!(11), json!(65), json!(600), Value::Null];
    assert_eq!(seconds(&now), before);
    assert_eq!(now["total"], 676);
    assert_eq!(
        (&now["phase"], &now["idle"]),
        (&"running".into(), &0.into())
    );
    assert_eq!(now["attempt"], 2);
    let lines = &row(&now, "tools")["lines"];
    assert!(
        lines
            .to_string()
            .contains("Downloading Command Line Tools\""),
        "{lines}"
    );

    // From now on the lines come as they are written.
    reader
        .drain(&mut &b"@setup at 50002\n@setup network\n"[..], login + 2)
        .unwrap();
    let now = view(&mut reader.progress, login + 32, Outcome::Running);
    assert_eq!(seconds(&now)[2..], [json!(600), json!(30)]);
    assert_eq!(now["total"], 706);

    // An attempt that failed with nobody there still explains itself.
    let mut reader = Reader::default();
    let failed = log.split_inclusive(|&b| b == b'\n').take(10);
    let failed: Vec<u8> = failed.flatten().copied().collect();
    reader.drain(&mut failed.as_slice(), login).unwrap();
    let now = view(&mut reader.progress, login, Outcome::Running);
    assert_eq!(now["failure"]["problem"], "Waiting for network.");
    // The private state still says how the try before ended.
    let state = reader.progress.settle(Outcome::Failed(9), 1000, login);
    assert_eq!(state, Outcome::Running);
    // A busy Mac reads the next try's first line late, and its end still counts.
    let next = &b"@setup try 50010\n"[..];
    reader.drain(&mut &*next, 50_013).unwrap();
    let state = reader.progress.settle(Outcome::Done, 50_010, 50_020);
    assert_eq!(state, Outcome::Done);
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
    assert_eq!(row(&now, "apps")["now"], "Installing Linearmouse, 2 of 2");

    // The final rebuild runs Homebrew again.
    feed(&mut progress, 2, &["@setup settings", "@setup final"]);
    feed(&mut progress, 3, &homebrew);
    feed(
        &mut progress,
        4,
        &[
            "@setup settings",
            "@setup failed sudo -n visudo -c",
            "@setup failed as_user /bin/bash setup-mac.sh",
        ],
    );
    let now = view(&mut progress, 5, Outcome::Failed(20));
    assert_eq!(row(&now, "settings")["state"], "done");
    assert_eq!(row(&now, "final")["state"], "failed");
    assert_eq!(now["retry"], 20);
    assert_eq!(
        now["failure"],
        json!({
            "step": 11,
            "times": 1,
            "hopeless": false,
            "problem": null,
            "command": "sudo -n visudo -c",
        })
    );
}

#[test]
fn a_step_that_keeps_failing_is_hopeless_until_setup_gets_past_it() {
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
        "onepassword-connect-read: ERROR: the settings file is damaged.",
    ];
    // A different failure in between starts the count again.
    for lines in [&network[..], &broken, &broken] {
        let now = attempt(0, lines, Outcome::Failed(65));
        assert_eq!(now["failure"]["hopeless"], false);
    }
    let now = attempt(30, &broken, Outcome::Failed(65));
    let failure = json!({
        "step": 11,
        "times": 3,
        "hopeless": true,
        "problem": "The settings file is damaged.",
        "command": null,
    });
    assert_eq!(now["failure"], failure);
    // The next try does not hide the reason, and nothing opens the Mac.
    let now = attempt(60, &network[..1], Outcome::Running);
    assert_eq!(now["failure"], failure);
    assert_eq!((&now["open"], &now["locked"]), (&11.into(), &true.into()));
    assert_eq!(row(&now, "final")["state"], "failed");
    // What every try printed is still there to read.
    assert_eq!(lines(row(&now, "final")).len(), 5);

    // Another step fails instead: setup did get further, or somewhere else.
    let now = attempt(90, &network, Outcome::Failed(20));
    assert_eq!(now["failure"]["hopeless"], false);
    let now = attempt(120, &broken[..2], Outcome::Running);
    assert_eq!(now["failure"], Value::Null);
}

#[test]
fn the_mac_is_covered_until_setup_ends_or_somebody_takes_it() {
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup build"]);
    feed(&mut progress, 10, &BUILD);
    let mut look = |now, outcome, processes: Option<&[Running]>| {
        progress.settle(outcome, u64::MAX, now);
        let mut sent = Progress::NOTHING_SENT;
        let view = progress.view(now, outcome, "coming", processes, &mut sent);
        json!([view["phase"], view["locked"]])
    };
    assert_eq!(look(309, Outcome::Running, None), json!(["running", true]));
    // One long build prints nothing for minutes.
    assert_eq!(look(310, Outcome::Running, None), json!(["stuck", true]));
    // Setup's own process is gone, whatever its state file says.
    assert_eq!(
        look(20, Outcome::Running, Some(&[])),
        json!(["stopped", true])
    );
    assert_eq!(look(20, Outcome::Failed(9), None), json!(["failed", true]));
    // A finished Mac says so until they start using it.
    assert_eq!(look(22, Outcome::Done, None), json!(["done", true]));

    // Once taken, no later try, window or reader covers it again.
    let state = std::env::temp_dir().join(format!("setup-taken-{}", std::process::id()));
    let choice = Choice::new(&state);
    // Nothing can be written there, as on a full disk: this reader still knows.
    assert!(!choice.taken());
    choice.listen(&b"released\n"[..]);
    assert!(choice.taken());
    // Every click counts, and a new reader finds the choice.
    fs::create_dir_all(&state).unwrap();
    assert!(!Choice::new(&state).taken());
    choice.listen(&b"released\nreleased\n"[..]);
    assert!(Choice::new(&state).taken());
    fs::remove_dir_all(state).unwrap();
    progress.taken = true;
    let now = view(&mut progress, 23, Outcome::Running);
    assert_eq!(
        json!([now["phase"], now["locked"]]),
        json!(["running", false])
    );
}

#[test]
fn a_redrawn_line_is_activity_while_its_count_moves() {
    // softwareupdate prints "\rDownloading: %.2f%%" and ends no line until the
    // download has finished.
    let mut reader = Reader::default();
    reader.progress.begin(0);
    let mut write = |bytes: &[u8], now| {
        reader.drain(&mut &bytes[..], now).unwrap();
        view(&mut reader.progress, now, Outcome::Running)
    };
    write(b"@setup tools\nDownloading Command Line Tools\n", 0);
    for minute in 1..=9 {
        let now = write(
            format!("\rDownloading: {minute}.25%").as_bytes(),
            minute * 60,
        );
        assert_eq!(now["idle"], 0);
        let now = row(&now, "tools")["now"].clone();
        assert_eq!(now, format!("Downloading: {minute}.25%"));
    }
    let now = write(b"\rDownloading: 100.00%\nDone.\n", 600);
    assert_eq!(
        lines(row(&now, "tools")),
        [
            "Downloading Command Line Tools",
            "Downloading: 100.00%",
            "Done."
        ]
    );

    // `xcodebuild -downloadComponent MetalToolchain` counts bytes, not percent.
    for part in 1..=4 {
        let line = format!("Downloading... ({part}.5 MB of 838.9 MB downloaded)\r");
        let now = write(line.as_bytes(), 600 + part * 20);
        assert_eq!(now["idle"], 0);
        assert_eq!(row(&now, "tools")["now"], line.trim_end());
    }

    // `curl -L URL -o FILE` in the Nix installer, whose server stopped sending:
    // its clock and speeds still change every second.
    write(
        b"\r  1 42.9M    1  488k    0     0   967k      0  0:00:45 --:--:--  0:00:45  967k",
        700,
    );
    write(
        b"\r  2 42.9M    2  976k    0     0   967k      0  0:00:45  0:00:01  0:00:44  967k",
        701,
    );
    for meter in [
        "\r  2 42.9M    2  976k    0     0   484k      0  0:01:30  0:00:02  0:01:28  484k",
        "\r  2 42.9M    2  976k    0     0   161k      0  0:04:31  0:00:06  0:04:25     0",
    ] {
        write(meter.as_bytes(), 900);
    }
    let now = write(
        b"\r  2 42.9M    2  976k    0     0   108k      0  0:06:46  0:05:01  0:06:37     0",
        1001,
    );
    assert_eq!(json!([now["idle"], now["phase"]]), json!([300, "stuck"]));
    // Its columns of numbers say nothing to a person, and are not shown.
    let shown = "Downloading... (4.5 MB of 838.9 MB downloaded)";
    assert_eq!(row(&now, "tools")["now"], shown);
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
    let now = progress.view(240, Outcome::Running, "coming", Some(&found), &mut sent);
    assert_eq!(
        (&now["idle"], &now["still"]),
        (&240.into(), &"Running softwareupdate".into())
    );
    let job = |index: usize| (&now["jobs"][index]["label"], &now["jobs"][index]["seconds"]);
    assert_eq!(job(0), (&"Running softwareupdate".into(), &240.into()));
    assert_eq!(job(1), (&"Running tee".into(), &1.into()));
    assert!(working(ps, 999).is_empty());
}

#[test]
fn late_apple_settings_keep_the_same_attempt_running() {
    let mut progress = Progress::default();
    progress.begin(0);
    feed(&mut progress, 0, &["@setup waiting"]);
    let mut look = |now, line: Option<&str>| {
        feed(&mut progress, now, line.as_slice());
        let view = view(&mut progress, now, Outcome::Running);
        json!([view["phase"], view["attempt"], view["step"]])
    };
    // Apple gives no deadline, so a long wait is not a fault.
    assert_eq!(look(300, None), json!(["waiting", 1, 0]));
    assert_eq!(
        look(301, Some("@setup preparing")),
        json!(["running", 1, 0])
    );
}

#[test]
fn an_emptied_log_keeps_the_window_going() {
    let dir = std::env::temp_dir().join(format!("setup-window-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let log = dir.join("log");
    let attempt = Attempt {
        uid: 501,
        started: 1,
        outcome: Outcome::Running,
        setup: 1,
    };
    let apps = |reader: &mut Reader| {
        let now = view(&mut reader.progress, 9, Outcome::Running);
        let apps = lines(row(&now, "apps")).join(",");
        (now["step"].as_u64().unwrap(), apps)
    };
    let mut reader = Reader::default();
    fs::write(&log, "@setup try 1\n@setup apps\none\n").unwrap();
    reader.follow(&log, &attempt, 1).unwrap();
    assert_eq!(apps(&mut reader), (9, "one".into()));

    // Another program emptied it in place, below what was read.
    fs::write(&log, "two\n").unwrap();
    reader.follow(&log, &attempt, 2).unwrap();
    assert_eq!(apps(&mut reader), (9, "one,two".into()));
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
            .view(2, Outcome::Running, "coming", None, &mut sent);
        row(&view, "preparing").clone()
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
