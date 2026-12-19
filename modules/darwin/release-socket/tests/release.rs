// The service and client contracts, over real Unix sockets, a real Git
// origin and real child processes. Every signal these tests cause goes to a
// process the test's own server instance started.

use release_socket::{read_frame, serve, write_frame, ServeConfig, EXIT, EX_TEMPFAIL, EX_USAGE, OUTPUT};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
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
        let base = if base.as_os_str().len() > 60 { PathBuf::from("/tmp") } else { base };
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
        .args(["-c", "user.name=test", "-c", "user.email=test@example.invalid"])
        .args(["-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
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
        &["clone", "--quiet", &origin.to_string_lossy(), &repository.to_string_lossy()],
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

const RECORDING_ENTRY: &str = "echo \"at $(git rev-parse HEAD) for $1\"\necho to-stderr >&2\n: > MARKER\nexit 3\n";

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
    assert!(output.contains(&format!("at {sha} for {sha}\n")), "{output}");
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
    assert!(output.contains("is not on origin/main; refused"), "{output}");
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
fn a_second_release_is_refused_while_one_holds_the_lock() {
    let fixture = fixture(RECORDING_ENTRY);
    let sha = head(&fixture.config.repository);
    let held = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&fixture.config.lock)
        .unwrap();
    held.lock().unwrap();
    let (mut client, server) = connect(fixture.config);
    client.write_all(format!("{sha}\n").as_bytes()).unwrap();
    let (output, code) = collect(&mut client);
    assert_eq!(code, EX_TEMPFAIL);
    assert_eq!(server.join().unwrap(), EX_TEMPFAIL);
    assert!(output.contains("refused, not queued"), "{output}");
    assert!(!fixture.marker.exists());
}

#[test]
fn a_client_that_goes_away_stops_the_release_with_sigterm() {
    let fixture = fixture(
        "trap ': > MARKER.term; exit 143' TERM\n: > MARKER\nwhile :; do sleep 0.1; done\n",
    );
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
