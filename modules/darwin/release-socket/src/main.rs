use release_socket::{listen, request, serve, ServeConfig, EX_USAGE};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::io;
use std::os::fd::FromRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: release-socket request <socket> <sha>\n       release-socket listen <dir> <command> [args...]\n       release-socket serve --repository <dir> --worktree <dir> --branch <name> --lock <file> --log <file> -- <command> [args...]";

fn serve_config(mut args: impl Iterator<Item = OsString>) -> Result<ServeConfig, String> {
    let mut options = BTreeMap::new();
    let mut command = Vec::new();
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy().into_owned();
        if arg == "--" {
            command.extend(args.by_ref());
            break;
        }
        if !matches!(
            arg.as_str(),
            "--repository" | "--worktree" | "--branch" | "--lock" | "--log"
        ) {
            return Err(format!("unexpected argument {arg}"));
        }
        let value = args
            .next()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{arg} requires a value"))?;
        if options.insert(arg.clone(), value).is_some() {
            return Err(format!("{arg} was supplied more than once"));
        }
    }
    let mut take = |name: &str| {
        options
            .remove(name)
            .ok_or_else(|| format!("missing {name}"))
    };
    let absolute = |name: &str, value: OsString| {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            Ok(path)
        } else {
            Err(format!("{name} must be an absolute path"))
        }
    };
    let config = ServeConfig {
        repository: absolute("--repository", take("--repository")?)?,
        worktree: absolute("--worktree", take("--worktree")?)?,
        branch: take("--branch")?.to_string_lossy().into_owned(),
        lock: absolute("--lock", take("--lock")?)?,
        log: absolute("--log", take("--log")?)?,
        command,
    };
    if config.command.is_empty() {
        return Err("a command is required after --".to_owned());
    }
    Ok(config)
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let code = match args.next().as_deref().and_then(|mode| mode.to_str()) {
        Some("request") => match (args.next(), args.next(), args.next()) {
            (Some(socket), Some(sha), None) => request(
                Path::new(&socket),
                &sha.to_string_lossy(),
                &mut io::stdout().lock(),
            ),
            _ => {
                eprintln!("{USAGE}");
                EX_USAGE
            }
        },
        Some("listen") => match (args.next(), args.collect::<Vec<_>>()) {
            // launchd's inetdCompatibility (Wait = true) passes the listening
            // socket as standard input.
            (Some(directory), command) if !command.is_empty() => listen(
                directory.into(),
                unsafe { UnixListener::from_raw_fd(0) },
                command,
            ),
            _ => {
                eprintln!("{USAGE}");
                EX_USAGE
            }
        },
        Some("serve") => match serve_config(args) {
            // `listen` passes the accepted connection as standard input.
            Ok(config) => serve(&config, unsafe { UnixStream::from_raw_fd(0) }),
            Err(error) => {
                eprintln!("release-socket: {error}\n{USAGE}");
                EX_USAGE
            }
        },
        _ => {
            eprintln!("{USAGE}");
            EX_USAGE
        }
    };
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
