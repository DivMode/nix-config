//! `t3-ensure-project`: make a GitHub repository usable in this machine's
//! T3 Code environment without anyone adding a folder by hand, and
//! optionally launch one thread in it, at most once per request id.
//!
//! It finds the repository's existing checkout under the developer folder
//! (by origin, not by folder name), clones it there only when none exists,
//! registers it with `t3 project add`, confirms T3 resolves it, and starts a
//! thread with `t3 thread start` in a new worktree from the default branch.
//! It prints one JSON object; see docs/operations/t3-repository-onboarding.md.

mod flow;
mod ledger;
mod repo;
mod system;
#[cfg(test)]
mod tests;

use flow::{ensure, Config, Request};
use ledger::Ledger;
use repo::Protocol;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;
use system::System;

const USAGE: &str = "usage: t3-ensure-project ensure --repo <owner/name|URL> \
[--objective <text> | --objective-file <path|->] [--request-id <id>] \
[--environment-id <id>] [--title <text>] [--base-ref <ref>] \
[--provider <instance> --model <slug>] [--protocol ssh|https] \
--developer-root <dir> --state-dir <dir> [--t3 <path>] [--t3-home <dir>] \
[--lock-wait-secs <n>]";

fn usage(message: &str) -> ! {
    eprintln!("t3-ensure-project: {message}\n{USAGE}");
    std::process::exit(2)
}

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("ensure") => {}
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return;
        }
        _ => usage("the only command is `ensure`"),
    }

    let mut req = Request::default();
    let mut objective_file = None;
    let mut developer_root = None;
    let mut state_dir = None;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut t3_home = std::env::var_os("T3CODE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".t3"));
    let mut t3 = None;
    let mut protocol = Protocol::Ssh;
    let mut lock_wait = 900;

    let rest: Vec<String> = args.collect();
    let mut i = 0;
    while i < rest.len() {
        let flag = rest[i].as_str();
        let value = rest
            .get(i + 1)
            .cloned()
            .unwrap_or_else(|| usage(&format!("{flag} needs a value")));
        match flag {
            "--repo" => req.repository = value,
            "--objective" => req.objective = Some(value),
            "--objective-file" => objective_file = Some(value),
            "--request-id" => req.request_id = Some(value),
            "--environment-id" => req.environment_id = Some(value),
            "--title" => req.title = Some(value),
            "--base-ref" => req.base_ref = Some(value),
            "--provider" => req.provider = Some(value),
            "--model" => req.model = Some(value),
            "--developer-root" => developer_root = Some(PathBuf::from(value)),
            "--state-dir" => state_dir = Some(PathBuf::from(value)),
            "--t3" => t3 = Some(PathBuf::from(value)),
            "--t3-home" => t3_home = PathBuf::from(value),
            "--protocol" => {
                protocol = match value.as_str() {
                    "ssh" => Protocol::Ssh,
                    "https" => Protocol::Https,
                    _ => usage("--protocol is ssh or https"),
                }
            }
            "--lock-wait-secs" => {
                lock_wait = value
                    .parse()
                    .unwrap_or_else(|_| usage("--lock-wait-secs is a number"))
            }
            _ => usage(&format!("unknown flag {flag}")),
        }
        i += 2;
    }
    if req.repository.is_empty() {
        usage("--repo is required");
    }
    if req.provider.is_some() != req.model.is_some() {
        usage("--provider and --model go together");
    }
    if let Some(source) = objective_file {
        if req.objective.is_some() {
            usage("pass --objective or --objective-file, not both");
        }
        let text = if source == "-" {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).map(|_| s)
        } else {
            std::fs::read_to_string(&source)
        };
        req.objective =
            Some(text.unwrap_or_else(|e| usage(&format!("cannot read the objective: {e}"))));
    }
    let developer_root = developer_root.unwrap_or_else(|| usage("--developer-root is required"));
    let state_dir = state_dir.unwrap_or_else(|| usage("--state-dir is required"));
    let host = System {
        t3: t3.unwrap_or_else(|| t3_home.join("bin/t3")),
        t3_home,
    };
    let cfg = Config {
        developer_root,
        protocol,
        confirm_attempts: 5,
        confirm_delay: Duration::from_secs(1),
    };
    let ledger = Ledger::new(state_dir, Duration::from_secs(lock_wait));
    let outcome = ensure(&host, &ledger, &cfg, &req);
    println!("{:#}", outcome.to_json(protocol));
    std::process::exit(outcome.status.exit_code());
}
