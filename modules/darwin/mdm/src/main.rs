//! Root activation and socket-activated sync share one private working directory.
mod prepare;
mod profiles;
mod sync;
mod webhook;

use std::env;
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn run(program: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(input);
    let result = child.wait_with_output()?;
    if !result.status.success() {
        return Err(format!("{program}: {}", result.status).into());
    }
    written?;
    Ok(result.stdout)
}

fn openssl(args: &[&str]) -> Result<Vec<u8>> {
    run("openssl", args, &[])
}

fn digest(data: &[u8]) -> Result<Vec<u8>> {
    run("openssl", &["dgst", "-sha256", "-binary"], data)
}

fn matches(path: &str, value: &[u8]) -> io::Result<bool> {
    Ok(Path::new(path).try_exists()? && fs::read(path)? == value)
}

// Only the lock holder writes. Stage in the private directory, including for
// publication, so readers never see incomplete files or permissive modes.
// Ownership and mode are reconciled even when the contents already match.
fn publish(path: &str, contents: &[u8], mode: u32, owner: Option<&str>) -> Result<()> {
    let target = if matches(path, contents)? {
        path
    } else {
        if Path::new("pending").try_exists()? {
            fs::remove_file("pending")?;
        }
        File::create_new("pending")?.write_all(contents)?;
        "pending"
    };
    if let Some(owner) = owner {
        run("/usr/sbin/chown", &[owner, target], &[])?;
    }
    fs::set_permissions(target, Permissions::from_mode(mode))?;
    if target != path {
        fs::rename(target, path)?;
    }
    Ok(())
}

fn save(path: &str, contents: &[u8]) -> Result<()> {
    publish(path, contents, 0o600, None)
}

fn uuid_shaped(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

fn lock() -> io::Result<File> {
    let file = File::options()
        .create(true)
        .append(true)
        .open("state.lock")?;
    file.lock()?;
    Ok(file)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("prepare") => {
            let _lock = lock()?;
            prepare::prepare(&args[1..])
        }
        Some("sync") => sync::sync(&args[1..], None),
        Some("webhook") => webhook::serve(&args[1..]),
        _ => Err("expected prepare, sync or webhook".into()),
    }
}
