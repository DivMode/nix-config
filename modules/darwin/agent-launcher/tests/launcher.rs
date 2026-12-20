use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::time::Duration;

const LAUNCHER: &str = env!("CARGO_BIN_EXE_nix-agent-launcher");

#[test]
fn inherits_socket_and_extra_fd_and_preserves_exit_code() {
    let (mut client, socket) = UnixStream::pair().unwrap();
    client.write_all(b"request\n").unwrap();
    let mut job = Command::new(LAUNCHER);
    job.args([
        "/bin/sh",
        "-c",
        "read -r line; echo \"$line\" >&9; echo out; echo err >&2; exit 23",
    ]);
    unsafe {
        job.pre_exec(|| {
            if libc::dup2(libc::STDIN_FILENO, 9) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let output = job
        .stdin(Stdio::from(OwnedFd::from(socket)))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(23), "{output:?}");
    assert_eq!(output.stdout, b"out\n");
    assert_eq!(output.stderr, b"err\n");
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut response = [0; 8];
    client.read_exact(&mut response).unwrap();
    assert_eq!(&response, b"request\n");
}

#[test]
fn forwards_to_child_then_exits_by_the_same_signal() {
    let (mut client, socket) = UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut job = Command::new(LAUNCHER);
    job.arg("/bin/cat");
    job.stdin(Stdio::from(OwnedFd::from(socket.try_clone().unwrap())))
        .stdout(Stdio::from(OwnedFd::from(socket)));
    let mut child = job.spawn().unwrap();
    drop(job);
    client.write_all(b"ready\n").unwrap();
    let mut echo = [0; 6];
    client.read_exact(&mut echo).unwrap();
    assert_eq!(&echo, b"ready\n");
    let pid = libc::pid_t::try_from(child.id()).unwrap();
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
    // EOF proves cat went away too, even if the launcher itself died early.
    assert_eq!(client.read(&mut echo).unwrap(), 0);
}
