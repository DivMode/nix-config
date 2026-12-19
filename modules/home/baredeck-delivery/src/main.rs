//! One reconciliation per launchd invocation. The remote tag, the release
//! workflow and the tested tap revision are the receipts, even across sleep.
use std::{
    env,
    path::Path,
    process::{Command, ExitCode, Stdio},
};

type Result<T> = std::result::Result<T, String>;
const APP: &str = "DivMode/baredeck";
const TAP: &str = "DivMode/homebrew-tap";
const BINARY: &str = "/Applications/BareDeck.app/Contents/MacOS/baredeck";

fn read(command: &mut Command) -> Result<String> {
    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "{:?} failed ({})",
            command.get_program(),
            output.status
        ));
    }
    String::from_utf8(output.stdout)
        .map(|s| s.trim().to_owned())
        .map_err(|e| e.to_string())
}

fn api(path: &str, query: &str) -> Result<String> {
    read(Command::new("gh").args(["api", path, "--jq", query]))
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    read(Command::new("git").current_dir(root).args(args))
}

fn check_checkout(root: &Path, repo: &str) -> Result<()> {
    let origin = format!("git@github.com:{repo}.git");
    if !root.starts_with("/Volumes/Data/Developer")
        || Path::new(&git(root, &["rev-parse", "--show-toplevel"])?) != root
        || git(root, &["remote", "get-url", "origin"])? != origin
        || git(root, &["remote", "get-url", "--push", "--all", "origin"])? != origin
    {
        return Err(format!("unexpected checkout or remote for {repo}"));
    }
    let config = |key| git(root, &["config", "--get", key]);
    if config("gpg.format")? != "ssh"
        || config("tag.gpgsign")? != "true"
        || config("commit.gpgsign")? != "true"
        || config("gpg.ssh.program")? != env::var("CONNECT_SIGNER").map_err(|e| e.to_string())?
        || config("core.sshcommand")? != env::var("CONNECT_TRANSPORT").map_err(|e| e.to_string())?
        || !config("user.signingkey")?.starts_with("ssh-ed25519 ")
    {
        return Err(format!("expected Connect signing and transport for {repo}"));
    }
    Ok(())
}

fn version(value: &str) -> Result<[u32; 3]> {
    let invalid = || format!("invalid stable version {value:?}");
    let mut parts = value.split('.');
    let mut part = || {
        parts
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(invalid)
    };
    let [x, y, z] = [part()?, part()?, part()?];
    if format!("{x}.{y}.{z}") != value {
        return Err(invalid());
    }
    Ok([x, y, z])
}

fn next_tag(latest: &str, declared: &str) -> Result<String> {
    let [major, minor, patch] = version(latest)?;
    let floor = version(declared)?;
    if floor[..2] < [major, minor][..] {
        return Err("refusing an older release line".into());
    }
    let [x, y, z] = if floor > [major, minor, patch] {
        floor
    } else {
        [major, minor, patch.checked_add(1).ok_or("patch overflow")?]
    };
    Ok(format!("v{x}.{y}.{z}"))
}

fn sha(text: &str) -> Result<&str> {
    if text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(text)
    } else {
        Err("missing or malformed commit".into())
    }
}

fn run_result(workflow: &str, branch: &str, commit: &str) -> Result<String> {
    api(&format!("repos/{APP}/actions/workflows/{workflow}.yml/runs?branch={branch}&head_sha={commit}&event=push&per_page=1"),
        ".workflow_runs[0] | if . == null then \"absent\" else .conclusion // .status end")
}

// Verify the object named by GitHub, including its signed name. A successful
// workflow alone is not evidence that the Mac signed a release from main.
fn verify_release(
    root: &Path,
    tip: &str,
    tag: &str,
    apply: bool,
) -> Result<(String, Option<String>)> {
    let object = api(&format!("repos/{APP}/git/ref/tags/{tag}"), ".object.sha")?;
    sha(&object)?;
    let reference = format!("refs/tags/{tag}");
    if apply
        && (git(root, &["rev-parse", "origin/main"])? != tip
            || git(root, &["tag", "--list", tag])?.is_empty())
    {
        git(
            root,
            &[
                "fetch",
                "--quiet",
                "--no-tags",
                "origin",
                "main",
                &format!("{reference}:{reference}"),
            ],
        )?;
    }
    if git(root, &["rev-parse", "origin/main"])? != tip
        || git(root, &["rev-parse", &reference])? != object
        || git(root, &["verify-tag", "--format=%(tag)", &object])? != tag
    {
        return Err("release tag or main does not match the signed history".into());
    }
    let released = git(root, &["rev-parse", &format!("{object}^{{commit}}")])?;
    if released == tip {
        return Ok((released, None));
    }
    // Git's first-parent history preserves merge order, including squash merges.
    let commits = git(
        root,
        &[
            "rev-list",
            "--first-parent",
            "--reverse",
            &format!("{released}..{tip}"),
        ],
    )?;
    let head = sha(commits.lines().next().ok_or("no new main commit")?)?;
    if git(root, &["rev-parse", &format!("{head}^1")])? != released {
        return Err("the last release is not on main's first-parent history".into());
    }
    Ok((released, Some(head.to_owned())))
}

// A tag is the only trigger allowed into the crates.io release environment.
fn release(root: &Path, head: &str, latest: &str, apply: bool) -> Result<()> {
    let ci = run_result("ci", "main", head)?;
    let package = run_result("release", "main", head)?;
    if ci != "success" || package != "success" {
        eprintln!("Holding {head}: CI {ci}, packaging {package}");
        return Ok(());
    }
    let cargo = api(
        &format!("repos/{APP}/contents/Cargo.toml?ref={head}"),
        ".content | @base64d",
    )?;
    let declared = cargo
        .lines()
        .take_while(|s| *s != "[dependencies]")
        .find_map(|s| s.strip_prefix("version = \"")?.strip_suffix('"'))
        .ok_or("no package version")?;
    let tag = next_tag(latest, declared)?;
    eprintln!("Green main {head} -> {tag}");
    if !apply {
        return Ok(());
    }
    let reference = format!("refs/tags/{tag}");
    if git(root, &["tag", "--list", &tag])?.is_empty() {
        git(
            root,
            &["tag", "-s", "-m", &format!("BareDeck {tag}"), &tag, head],
        )?;
    } else {
        // A previous push may have failed after signing. Never move a tag.
        if git(root, &["rev-parse", &format!("{reference}^{{commit}}")])? != head {
            return Err(format!("{tag} already names another commit"));
        }
        git(root, &["verify-tag", &reference])?;
    }
    git(root, &["push", "origin", &reference])?;
    Ok(())
}

// A workflow on the old tap head can itself change the cask. Require a
// successful run on the resulting commit before giving that revision to Nix.
fn tested_tap(published: &str, tag: &str, apply: bool) -> Result<Option<String>> {
    let rev = api(&format!("repos/{TAP}/commits/main"), ".sha")?;
    sha(&rev)?;
    let last = api(&format!("repos/{TAP}/actions/workflows/baredeck.yml/runs?event=workflow_dispatch&branch=main&per_page=1"),
        ".workflow_runs[] | [.created_at,.head_sha,(.conclusion // .status)] | @tsv")?;
    let fields: Vec<_> = last.split_whitespace().collect();
    if let [time, tested, result] = fields.as_slice() {
        if *time >= published {
            match *result {
                "success" if *tested == rev => {
                    let cask = api(
                        &format!("repos/{TAP}/contents/Casks/baredeck.rb?ref={rev}"),
                        ".content | @base64d",
                    )?;
                    if !cask
                        .lines()
                        .any(|s| s.trim() == format!("version \"{}\"", &tag[1..]))
                    {
                        return Err(format!("tested cask does not match {tag}"));
                    }
                    return Ok(Some(rev));
                }
                "success" => (),
                other => {
                    eprintln!("Tap checks for {tag}: {other}");
                    return Ok(None);
                }
            }
        }
    }
    eprintln!("Requesting tap build and tests for {tag} at {rev}");
    if apply {
        read(Command::new("gh").args([
            "workflow",
            "run",
            "baredeck.yml",
            "--repo",
            TAP,
            "--ref",
            "main",
        ]))?;
    }
    Ok(None)
}

// Check committed changes separately so a working-tree edit cannot mask a
// change to a script on the retry branch or in the recovered squash.
fn outside_delivery(nix: &Path, target: &str) -> Result<String> {
    git(
        nix,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "main",
            target,
            "--",
            ".",
            ":(exclude)flake.lock",
            ":(exclude)modules/home/baredeck.toml",
        ],
    )
}

// GitHub can finish a squash merge before gh receives the response. Only
// finish that exact local fast-forward, never pull unrelated configuration.
fn finish_merge(nix: &Path, branch: &str, remote: &str, rev: &str) -> Result<()> {
    let commit = api(
        &format!("repos/DivMode/nix-config/pulls?base=main&state=closed&head=DivMode:chore/baredeck-{rev}"),
        &format!(".[] | select(.merged_at != null and .merge_commit_sha == \"{remote}\") | .head.sha"),
    )?;
    sha(&commit)?;
    let tree = api(
        &format!("repos/DivMode/nix-config/commits/{commit}"),
        ".commit.tree.sha",
    )?;
    git(nix, &["fetch", "--quiet", "--no-tags", "origin", "main"])?;
    if git(nix, &["rev-parse", &format!("{remote}^{{tree}}")])? != tree
        || (branch != "main" && git(nix, &["rev-parse", "HEAD"])? != commit)
    {
        return Err("checkout or merged tree differs from the delivery PR".into());
    }
    let other = outside_delivery(nix, remote)?;
    if !other.is_empty() {
        return Err(format!("unexpected files in merged delivery:\n{other}"));
    }
    git(nix, &["diff", "--quiet", "HEAD", "--", "flake.lock"])?;
    if git(nix, &["branch", "--show-current"])? != branch {
        return Err("checkout changed during recovery".into());
    }
    if branch != "main" {
        git(nix, &["switch", "main"])?;
    }
    git(nix, &["merge", "--ff-only", remote])?;
    Ok(())
}

fn delivery_checkout(nix: &Path, branch: &str, rev: &str) -> Result<()> {
    let retry = branch == format!("chore/baredeck-{rev}");
    if branch != "main" && !retry {
        return Err(format!("unexpected delivery branch {branch}"));
    }
    let committed = outside_delivery(nix, "HEAD")?;
    let status = git(
        nix,
        &[
            "status",
            "--porcelain",
            "--no-renames",
            "--untracked-files=all",
        ],
    )?;
    // A save can be staged or unstaged. Preserve partial staging, deletions
    // and type changes for manual review. Only a retry can own a dirty lock.
    let blocking: Vec<_> = committed
        .lines()
        .chain(status.lines().filter(|line| match line.trim_start() {
            "M modules/home/baredeck.toml" | "M  modules/home/baredeck.toml" => false,
            "M flake.lock" if retry => false,
            _ => true,
        }))
        .collect();
    if !blocking.is_empty() {
        return Err(format!(
            "nix-config changes block delivery:\n{}",
            blocking.join("\n")
        ));
    }
    Ok(())
}

fn deliver(nix: &Path, app: &Path, mode: &str) -> Result<()> {
    let apply = mode == "--apply";
    check_checkout(nix, "DivMode/nix-config")?;
    check_checkout(app, APP)?;
    if api("user", ".login")? != "DivMode" {
        return Err("unexpected GitHub identity".into());
    }
    let head = api(&format!("repos/{APP}/commits/main"), ".sha")?;
    sha(&head)?;
    let latest = api(
        &format!("repos/{APP}/releases/latest"),
        "[.tag_name,.published_at] | @tsv",
    )?;
    let (tag, published) = latest.split_once('\t').ok_or("missing release")?;
    let number = tag.strip_prefix('v').ok_or("unexpected release tag")?;
    version(number)?;
    let (released, next) = verify_release(app, &head, tag, apply)?;
    let expected = format!("BareDeck {number}");
    let branch = git(nix, &["branch", "--show-current"])?;
    let installed =
        Path::new(BINARY).exists() && read(Command::new(BINARY).arg("--version"))? == expected;
    // Serialize releases. A draft, in-flight build or failed tag must not
    // be skipped by a second merge while the first one is being published.
    let pending = api(
        &format!("repos/{APP}/tags?per_page=100"),
        ".[] | select(.name | test(\"^v[0-9]+\\\\.[0-9]+\\\\.[0-9]+$\")) | .name",
    )?;
    let current = version(number)?;
    if let Some(newer) = pending
        .lines()
        .find(|t| version(&t[1..]).is_ok_and(|v| v > current))
    {
        eprintln!("Waiting for publication of {newer}");
        return Ok(());
    }
    let result = run_result("release", tag, &released)?;
    if result != "success" {
        eprintln!("Holding {tag}: release {result}");
        return Ok(());
    }
    if branch != "main" && !branch.starts_with("chore/baredeck-") {
        eprintln!("Waiting for nix-config main");
        return Ok(());
    }
    let Some(rev) = tested_tap(published, tag, apply)? else {
        return Ok(());
    };
    // The cask can already be installed when the pin PR has yet to land
    // or the checkout has yet to fast-forward to the squash commit.
    let remote = api("repos/DivMode/nix-config/commits/main", ".sha")?;
    sha(&remote)?;
    let pinned = api(
        &format!("repos/DivMode/nix-config/contents/flake.lock?ref={remote}"),
        ".content | @base64d | fromjson | .nodes[\"homebrew-divmode-tap\"].locked.rev",
    )? == rev;
    let current_main = git(nix, &["rev-parse", "main"])? == remote;
    if installed && pinned && current_main && branch == "main" {
        if let Some(commit) = next {
            return release(app, &commit, number, apply);
        }
        return Ok(());
    }
    eprintln!("Verified {tag}, tap {rev}");
    if mode == "--check" {
        return Ok(());
    }
    // Fail before queuing and repeat after admission. Never run edited scripts.
    delivery_checkout(nix, &branch, &rev)?;
    if apply {
        // Admission can take minutes. Queue this immutable store program,
        // then check the release and checkout again before running any script.
        let status = Command::new("membrake")
            .args(["exec", "--label", "baredeck: deploy tested cask", "--"])
            .arg(env::current_exe().map_err(|e| e.to_string())?)
            .arg("--install")
            .arg(nix)
            .arg(app)
            .status()
            .map_err(|e| e.to_string())?;
        return status
            .success()
            .then_some(())
            .ok_or_else(|| format!("installation failed ({status})"));
    }
    if !current_main {
        if !pinned || !installed {
            return Err("waiting for current nix-config main".into());
        }
        return finish_merge(nix, &branch, &remote, &rev);
    }
    if git(nix, &["branch", "--show-current"])? != branch
        || git(nix, &["rev-parse", "main"])? != remote
    {
        return Err("checkout changed before installation".into());
    }
    let status = Command::new(nix.join("scripts/update.sh"))
        .current_dir(nix)
        .arg("baredeck")
        .env("BAREDECK_TESTED_REV", &rev)
        .env("BAREDECK_EXPECTED_VERSION", &expected)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("Nix activation or pin update failed ({status})"));
    }
    if read(Command::new(BINARY).arg("--version"))? != expected {
        return Err("installed version mismatch".into());
    }
    eprintln!("Verified installed {expected}");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().collect();
    if args.len() != 4 || !matches!(args[1].as_str(), "--check" | "--apply" | "--install") {
        eprintln!("usage: baredeck-delivery --check|--apply NIX_CONFIG BAREDECK");
        return ExitCode::FAILURE;
    }
    match deliver(Path::new(&args[2]), Path::new(&args[3]), &args[1]) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("BareDeck delivery: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn delivery_accepts_layout_and_reports_all_other_edits() {
        let dir = env::temp_dir().join(format!("baredeck-checkout-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir_all(dir.join("modules/home")).unwrap();
        let deck = dir.join("modules/home/baredeck.toml");
        fs::write(&deck, "original").unwrap();
        fs::write(dir.join("flake.lock"), "base").unwrap();
        fs::write(dir.join("update.sh"), "original").unwrap();
        let run = |args: &[&str]| git(&dir, args).unwrap();
        let commit = || {
            run(&[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-am",
                "fixture",
            ]);
        };
        run(&["init", "-b", "main"]);
        run(&["add", "."]);
        commit();
        fs::write(&deck, "saved").unwrap();
        delivery_checkout(&dir, "main", "abc").unwrap();
        run(&["add", "modules/home/baredeck.toml"]);
        delivery_checkout(&dir, "main", "abc").unwrap();
        let retry = "chore/baredeck-abc";
        run(&["switch", "-c", retry]);
        fs::write(dir.join("flake.lock"), "pin").unwrap();
        delivery_checkout(&dir, retry, "abc").unwrap();
        commit();
        delivery_checkout(&dir, retry, "abc").unwrap();
        fs::write(dir.join("update.sh"), "edited").unwrap();
        fs::write(dir.join("untracked"), "other").unwrap();
        run(&["add", "update.sh"]);
        let paths = delivery_checkout(&dir, retry, "abc").unwrap_err();
        assert!(
            paths.contains("update.sh") && paths.contains("untracked"),
            "{paths}"
        );
        commit();
        // Even after committing, a script change on a retry branch still blocks.
        assert!(delivery_checkout(&dir, retry, "abc")
            .unwrap_err()
            .contains("update.sh"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn automatic_patch_or_declared_bump() {
        assert_eq!(next_tag("0.7.10", "0.7.11").as_deref(), Ok("v0.7.11"));
        assert_eq!(next_tag("0.7.12", "0.7.11").as_deref(), Ok("v0.7.13"));
        assert_eq!(next_tag("0.7.12", "0.8.0").as_deref(), Ok("v0.8.0"));
        assert!(next_tag("0.8.0", "0.7.11").is_err());
        assert!(next_tag("0.7.11-beta", "0.7.11").is_err());
    }
}
