// The service and client contracts, over real Unix sockets, a real Git
// origin and real child processes. Every signal these tests cause goes to a
// process the test's own server instance started.

use release_socket::{
    read_frame, serve, write_frame, ServeConfig, EXIT, EX_TEMPFAIL, EX_USAGE, OUTPUT,
};
use std::fs;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        // Short, because a Unix socket path must fit in 104 bytes on macOS.
        let base = std::env::temp_dir();
        let base = if base.as_os_str().len() > 60 {
            PathBuf::from("/tmp")
        } else {
            base
        };
        let path = base.join(format!(
            "rs-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&path).unwrap();
        Temp(path.canonicalize().unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

struct Fixture {
    temp: Temp,
    config: ServeConfig,
    marker: PathBuf,
}

/// An origin whose main holds `entry.sh`, and a clone as the canonical
/// checkout. `entry.sh` records where it ran and exits 3.
fn fixture(entry: &str) -> Fixture {
    let temp = Temp::new();
    let origin = temp.0.join("origin");
    let repository = temp.0.join("checkout");
    let marker = temp.0.join("ran");
    fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "--quiet"]);
    fs::write(
        origin.join("entry.sh"),
        entry.replace("MARKER", &marker.to_string_lossy()),
    )
    .unwrap();
    git(&origin, &["add", "entry.sh"]);
    git(&origin, &["commit", "--quiet", "-m", "entry"]);
    git(
        &temp.0,
        &[
            "clone",
            "--quiet",
            &origin.to_string_lossy(),
            &repository.to_string_lossy(),
        ],
    );
    let config = ServeConfig {
        worktree: temp.0.join("worktree"),
        branch: "main".to_owned(),
        lock: temp.0.join("lock"),
        log: temp.0.join("log"),
        command: vec!["/bin/sh".into(), "entry.sh".into()],
        repository,
    };
    Fixture {
        temp,
        config,
        marker,
    }
}

const RECORDING_ENTRY: &str =
    "echo \"at $(git rev-parse HEAD) for $1\"\necho to-stderr >&2\n: > MARKER\nexit 3\n";

/// Starts the server on one end of a socket pair and returns the other end
/// with the thread that yields the server's exit status.
fn connect(config: ServeConfig) -> (UnixStream, thread::JoinHandle<i32>) {
    let (client, server) = UnixStream::pair().unwrap();
    let handle = thread::spawn(move || serve(&config, server));
    (client, handle)
}

/// Reads frames to the exit frame: (output, exit status).
fn collect(client: &mut UnixStream) -> (String, i32) {
    let mut output = Vec::new();
    loop {
        match read_frame(client).unwrap() {
            Some((OUTPUT, payload)) => output.extend(payload),
            Some((EXIT, payload)) => {
                let code = String::from_utf8(payload).unwrap().parse().unwrap();
                return (String::from_utf8(output).unwrap(), code);
            }
            other => panic!("unexpected frame {other:?}"),
        }
    }
}

fn head(repository: &Path) -> String {
    git(repository, &["rev-parse", "origin/main"])
}

#[test]
fn main_sha_runs_in_the_worktree_and_reports_the_exit_status() {
    let fixture = fixture(RECORDING_ENTRY);
    let sha = head(&fixture.config.repository);
    let log = fixture.config.log.clone();
    let (mut client, server) = connect(fixture.config);
    client.write_all(format!("{sha}\n").as_bytes()).unwrap();
    let (output, code) = collect(&mut client);
    assert_eq!(code, 3);
    assert_eq!(server.join().unwrap(), 3);
    assert!(
        output.contains(&format!("at {sha} for {sha}\n")),
        "{output}"
    );
    assert!(output.contains("to-stderr\n"), "{output}");
    assert!(fixture.marker.exists());
    let logged = fs::read_to_string(log).unwrap();
    assert!(logged.contains(&format!("at {sha} for {sha}")), "{logged}");
    assert!(logged.contains("exit 3"), "{logged}");
}

#[test]
fn a_commit_that_is_not_on_the_branch_is_refused_before_running_anything() {
    let fixture = fixture(RECORDING_ENTRY);
    let repository = &fixture.config.repository;
    git(repository, &["checkout", "--quiet", "-b", "unmerged"]);
    fs::write(repository.join("entry.sh"), "echo unreviewed\n: > MARKER\n").unwrap();
    git(repository, &["commit", "--quiet", "-am", "unreviewed"]);
    let sha = git(repository, &["rev-parse", "HEAD"]);
    let (mut client, server) = connect(fixture.config);
    client.write_all(format!("{sha}\n").as_bytes()).unwrap();
    let (output, code) = collect(&mut client);
    assert_eq!(code, 1);
    assert_eq!(server.join().unwrap(), 1);
    assert!(
        output.contains("is not on origin/main; refused"),
        "{output}"
    );
    assert!(!fixture.marker.exists());
    assert!(!fixture.temp.0.join("worktree").exists());
}

#[test]
fn a_request_that_is_not_a_sha_is_refused() {
    for request in [
        "main\n",
        "ABCDEF0123456789ABCDEF0123456789ABCDEF01\n",
        "0123456789abcdef0123456789abcdef0123456\n",
        "0123456789abcdef0123456789abcdef01234567",
        "0123456789abcdef0123456789abcdef01234567\nextra",
    ] {
        let fixture = fixture(RECORDING_ENTRY);
        let (mut client, server) = connect(fixture.config);
        client.write_all(request.as_bytes()).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let (_, code) = collect(&mut client);
        assert_eq!(code, EX_USAGE, "{request:?}");
        assert_eq!(server.join().unwrap(), EX_USAGE);
        assert!(!fixture.marker.exists());
    }
}

#[test]
fn a_second_release_is_refused_while_the_first_runs_and_the_lock_frees_after() {
    let fixture = fixture(": > MARKER\nwhile [ ! -e MARKER.go ]; do sleep 0.05; done\nexit 3\n");
    let go = PathBuf::from(format!("{}.go", fixture.marker.display()));
    let sha = head(&fixture.config.repository);
    let (mut first, first_server) = connect(fixture.config.clone());
    first.write_all(format!("{sha}\n").as_bytes()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !fixture.marker.exists() {
        assert!(Instant::now() < deadline, "the first release never started");
        thread::sleep(Duration::from_millis(20));
    }

    let (mut second, second_server) = connect(fixture.config.clone());
    // A second release that got the lock would wait for `go` too: fail, not hang.
    second
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    second.write_all(format!("{sha}\n").as_bytes()).unwrap();
    let (output, code) = collect(&mut second);
    assert_eq!(code, EX_TEMPFAIL);
    assert_eq!(second_server.join().unwrap(), EX_TEMPFAIL);
    assert!(output.contains("refused, not queued"), "{output}");

    fs::write(&go, "").unwrap();
    assert_eq!(collect(&mut first).1, 3);
    assert_eq!(first_server.join().unwrap(), 3);

    let (mut third, third_server) = connect(fixture.config);
    third.write_all(format!("{sha}\n").as_bytes()).unwrap();
    assert_eq!(collect(&mut third).1, 3);
    assert_eq!(third_server.join().unwrap(), 3);
}

#[test]
fn a_commit_pushed_after_the_last_release_is_fetched_and_checked_out() {
    let fixture = fixture(RECORDING_ENTRY);
    let first = head(&fixture.config.repository);
    let (mut client, server) = connect(fixture.config.clone());
    client.write_all(format!("{first}\n").as_bytes()).unwrap();
    assert_eq!(collect(&mut client).1, 3);
    server.join().unwrap();

    let origin = fixture.temp.0.join("origin");
    fs::write(origin.join("next"), "").unwrap();
    git(&origin, &["add", "next"]);
    git(&origin, &["commit", "--quiet", "-m", "next"]);
    let next = git(&origin, &["rev-parse", "HEAD"]);
    assert_ne!(next, first);
    let (mut client, server) = connect(fixture.config.clone());
    client.write_all(format!("{next}\n").as_bytes()).unwrap();
    let (output, code) = collect(&mut client);
    assert_eq!(code, 3, "{output}");
    server.join().unwrap();
    assert!(
        output.contains(&format!("at {next} for {next}\n")),
        "{output}"
    );
    assert_eq!(head(&fixture.config.repository), first);
}

// One push asks two services of the same repository at the same moment.
#[test]
fn another_service_fetching_the_same_repository_does_not_block_this_one() {
    let fixture = fixture(RECORDING_ENTRY);
    let first = head(&fixture.config.repository);
    let (mut client, server) = connect(fixture.config.clone());
    client.write_all(format!("{first}\n").as_bytes()).unwrap();
    assert_eq!(collect(&mut client).1, 3);
    server.join().unwrap();

    let origin = fixture.temp.0.join("origin");
    git(
        &origin,
        &["commit", "--quiet", "--allow-empty", "-m", "next"],
    );
    let next = git(&origin, &["rev-parse", "HEAD"]);
    // What a fetch in progress leaves in the repository: a lock on its ref.
    for name in git(
        &fixture.config.repository,
        &["for-each-ref", "--format=%(refname)", "refs/release-socket"],
    )
    .lines()
    {
        let lock = fixture.config.repository.join(".git").join(name);
        fs::write(lock.with_extension("lock"), "").unwrap();
    }
    let (mut client, server) = connect(ServeConfig {
        worktree: fixture.temp.0.join("second"),
        lock: fixture.temp.0.join("second-lock"),
        ..fixture.config
    });
    client.write_all(format!("{next}\n").as_bytes()).unwrap();
    let (output, code) = collect(&mut client);
    assert_eq!(code, 3, "{output}");
    server.join().unwrap();
}

// A commit that drops an ignore rule turns the files an earlier release
// generated under it into untracked ones, which the next release would refuse.
#[test]
fn generated_files_a_commit_stops_ignoring_do_not_block_the_next_release() {
    let fixture = fixture(
        "echo \"at $(git rev-parse HEAD)\"\nif [ -e .gitignore ]; then mkdir -p generated && : > generated/output; fi\nexit 3\n",
    );
    let origin = fixture.temp.0.join("origin");
    let release = |sha: &str| {
        let (mut client, server) = connect(fixture.config.clone());
        client.write_all(format!("{sha}\n").as_bytes()).unwrap();
        let (output, code) = collect(&mut client);
        server.join().unwrap();
        assert_eq!(code, 3, "{output}");
    };

    fs::write(origin.join(".gitignore"), "generated/\n").unwrap();
    git(&origin, &["add", ".gitignore"]);
    git(&origin, &["commit", "--quiet", "-m", "ignore"]);
    release(&git(&origin, &["rev-parse", "HEAD"]));
    assert!(fixture.config.worktree.join("generated/output").exists());

    git(&origin, &["rm", "--quiet", ".gitignore"]);
    git(&origin, &["commit", "--quiet", "-m", "stop ignoring"]);
    let unignored = git(&origin, &["rev-parse", "HEAD"]);
    release(&unignored);
    release(&unignored);
}

#[test]
fn a_worktree_with_local_changes_is_refused() {
    let fixture = fixture(RECORDING_ENTRY);
    let sha = head(&fixture.config.repository);
    let (mut client, server) = connect(fixture.config.clone());
    client.write_all(format!("{sha}\n").as_bytes()).unwrap();
    assert_eq!(collect(&mut client).1, 3);
    server.join().unwrap();
    fs::remove_file(&fixture.marker).unwrap();

    fs::write(fixture.config.worktree.join("stray"), "").unwrap();
    let (mut client, server) = connect(fixture.config.clone());
    client.write_all(format!("{sha}\n").as_bytes()).unwrap();
    let (output, code) = collect(&mut client);
    assert_eq!(code, 1);
    server.join().unwrap();
    assert!(output.contains("has local changes"), "{output}");
    assert!(!fixture.marker.exists());
}

#[test]
fn a_client_gone_before_the_release_starts_never_starts_it() {
    let fixture = fixture(RECORDING_ENTRY);
    let sha = head(&fixture.config.repository);
    let log = fixture.config.log.clone();
    // Holds the worktree checkout, the last step before the release, until
    // the client has gone: a job cancelled while the service prepares.
    let preparing = fixture.temp.0.join("preparing");
    let go = fixture.temp.0.join("go");
    let hook = fixture.config.repository.join(".git/hooks/post-checkout");
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\n: > '{}'\nwhile [ ! -e '{}' ]; do sleep 0.05; done\n",
            preparing.display(),
            go.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let (mut client, server) = connect(fixture.config);
    client.write_all(format!("{sha}\n").as_bytes()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !preparing.exists() {
        assert!(
            Instant::now() < deadline,
            "the service never reached the checkout"
        );
        thread::sleep(Duration::from_millis(20));
    }
    drop(client);
    fs::write(&go, "").unwrap();
    assert_eq!(server.join().unwrap(), 1);
    assert!(!fixture.marker.exists());
    let logged = fs::read_to_string(log).unwrap();
    assert!(logged.contains("not starting it"), "{logged}");
}

#[test]
fn a_client_that_goes_away_stops_the_release_with_sigterm() {
    let fixture =
        fixture("trap ': > MARKER.term; exit 143' TERM\n: > MARKER\nwhile :; do sleep 0.1; done\n");
    let terminated = PathBuf::from(format!("{}.term", fixture.marker.display()));
    let sha = head(&fixture.config.repository);
    let (mut client, server) = connect(fixture.config);
    client.write_all(format!("{sha}\n").as_bytes()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !fixture.marker.exists() {
        assert!(Instant::now() < deadline, "the release never started");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!terminated.exists());
    drop(client);
    assert_eq!(server.join().unwrap(), 143);
    assert!(terminated.exists(), "the release did not receive SIGTERM");
}

/// Asks the service at `socket` for the head of `main`.
fn ask(socket: &Path, sha: &str) -> UnixStream {
    let mut client = UnixStream::connect(socket).unwrap();
    client.write_all(format!("{sha}\n").as_bytes()).unwrap();
    client
}

#[test]
fn the_listener_serves_each_release_and_finishes_the_last_one_before_it_stops() {
    let fixture = fixture(
        "echo \"started $1\"\n[ -e MARKER ] && while [ ! -e MARKER.go ]; do sleep 0.1; done\n: > MARKER\nexit 4\n",
    );
    let go = PathBuf::from(format!("{}.go", fixture.marker.display()));
    let sha = head(&fixture.config.repository);
    let socket = fixture.temp.0.join("s");
    let binary = env!("CARGO_BIN_EXE_release-socket");
    let config = &fixture.config;
    let mut listener = Command::new(binary)
        .arg("listen")
        .arg(config.repository.join(".git/HEAD"))
        .args([binary, "serve", "--branch", "main", "--repository"])
        .arg(&config.repository)
        .arg("--worktree")
        .arg(&config.worktree)
        .arg("--lock")
        .arg(&config.lock)
        .arg("--log")
        .arg(&config.log)
        .arg("--")
        .args(&config.command)
        .stdin(OwnedFd::from(UnixListener::bind(&socket).unwrap()))
        .spawn()
        .unwrap();

    let (output, code) = collect(&mut ask(&socket, &sha));
    assert_eq!((output.contains("started"), code), (true, 4), "{output}");

    let mut second = ask(&socket, &sha);
    let mut output = String::new();
    while !output.contains("started") {
        let (kind, payload) = read_frame(&mut second).unwrap().unwrap();
        assert_eq!(kind, OUTPUT, "the second release never started: {output}");
        output.push_str(&String::from_utf8(payload).unwrap());
    }
    let stopped = Command::new("/bin/kill")
        .arg(listener.id().to_string())
        .status()
        .unwrap();
    assert!(stopped.success());
    // Long enough for a listener that does not wait to be gone.
    thread::sleep(Duration::from_millis(500));
    assert_eq!(listener.try_wait().unwrap(), None);
    fs::write(&go, "").unwrap();
    assert_eq!(collect(&mut second).1, 4);
    assert_eq!(listener.wait().unwrap().code(), Some(0));
}

/// A stand-in service on a filesystem socket for the client binary.
fn client_run(frames: Vec<(u8, Vec<u8>)>) -> (std::process::Output, String) {
    let temp = Temp::new();
    let socket = temp.0.join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = thread::spawn(move || {
        let (mut connection, _) = listener.accept().unwrap();
        let mut request = [0u8; 41];
        connection.read_exact(&mut request).unwrap();
        for (kind, payload) in frames {
            write_frame(&mut connection, kind, &payload).unwrap();
        }
        String::from_utf8(request.to_vec()).unwrap()
    });
    let output = Command::new(env!("CARGO_BIN_EXE_release-socket"))
        .arg("request")
        .arg(&socket)
        .arg("0123456789abcdef0123456789abcdef01234567")
        .output()
        .unwrap();
    (output, server.join().unwrap())
}

#[test]
fn the_client_prints_output_and_exits_with_the_reported_status() {
    let (output, request) = client_run(vec![
        (OUTPUT, b"hello ".to_vec()),
        (OUTPUT, b"world\n".to_vec()),
        (EXIT, b"3".to_vec()),
    ]);
    assert_eq!(request, "0123456789abcdef0123456789abcdef01234567\n");
    assert_eq!(output.stdout, b"hello world\n");
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn the_client_fails_when_the_service_ends_without_an_exit_status() {
    let (output, _) = client_run(vec![(OUTPUT, b"exit 0\n".to_vec())]);
    assert_eq!(output.stdout, b"exit 0\n");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn the_client_refuses_a_malformed_sha_without_connecting() {
    let output = Command::new(env!("CARGO_BIN_EXE_release-socket"))
        .args(["request", "/nonexistent/socket", "main"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(EX_USAGE));
}
