//! Runs only at activation, in the root-only signing directory with umask 077.
use std::collections::BTreeSet;
use std::env;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn run(program: &str, args: &[&str]) -> io::Result<String> {
    let output = Command::new(program).args(args).output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "{program} {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    String::from_utf8(output.stdout).map_err(io::Error::other)
}

fn requirement(identifier: &str) -> io::Result<String> {
    // One atomic PEM file avoids replacing a grant on an interrupted first run.
    if !Path::new("identity.pem").try_exists()? {
        run(
            "openssl",
            &[
                "req",
                "-new",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-noenc",
                "-quiet",
                "-days",
                "36500",
                "-subj",
                "/CN=Nix Agent Launcher",
                "-addext",
                "basicConstraints=critical,CA:FALSE",
                "-addext",
                "keyUsage=critical,digitalSignature",
                "-addext",
                "extendedKeyUsage=critical,codeSigning",
                "-keyout",
                "identity.new",
                "-out",
                "identity.new",
            ],
        )?;
        fs::rename("identity.new", "identity.pem")?;
    }
    fs::set_permissions("identity.pem", Permissions::from_mode(0o600))?;
    // Apple's certificate leaf syntax takes the SHA-1 fingerprint of the
    // certificate. rcodesign signs the code itself with SHA-256.
    let output = run(
        "openssl",
        &[
            "x509",
            "-in",
            "identity.pem",
            "-noout",
            "-fingerprint",
            "-sha1",
        ],
    )?;
    let (_, fingerprint) = output
        .trim()
        .split_once('=')
        .ok_or_else(|| io::Error::other("missing certificate fingerprint"))?;
    let hash = fingerprint.replace(':', "").to_ascii_lowercase();
    Ok(format!(
        "identifier \"{identifier}\" and certificate leaf = H\"{hash}\""
    ))
}

fn verify(path: &str, expected: &str) -> io::Result<String> {
    run(
        "codesign",
        &["--verify", "--strict", "-R", "requirement", path],
    )?;
    let display = run("codesign", &["-d", "-r-", path])?;
    let actual = display.trim().strip_prefix("designated => ");
    if actual != Some(expected) {
        return Err(io::Error::other(format!(
            "unexpected designated requirement: {display}"
        )));
    }
    Ok(expected.to_owned())
}

fn main() -> io::Result<()> {
    let args = env::args().collect::<Vec<_>>();
    let [_, source, launcher, identifier, commands, template] = args.as_slice() else {
        return Err(io::Error::other(
            "expected source, destination, identifier, commands and profile template",
        ));
    };
    let expected = requirement(identifier)?;
    run(
        "csreq",
        &["-r", &format!("={expected}"), "-b", "requirement"],
    )?;
    // Compare the unsigned input bytes. Signing changes the Mach-O itself,
    // including the signing time, even if the input is identical.
    let input = fs::read(source)?;
    if fs::read("input").ok().as_ref() != Some(&input)
        || !Path::new(launcher).try_exists()?
        || verify(launcher, &expected).is_err()
    {
        run(
            "rcodesign",
            &[
                "sign",
                "-C",
                "/dev/null",
                "--timestamp-url",
                "none",
                "--pem-file",
                "identity.pem",
                "--binary-identifier",
                identifier,
                "--code-requirements-file",
                "requirement",
                "--code-signature-flags",
                "runtime",
                source,
                "launcher.new",
            ],
        )?;
        verify("launcher.new", &expected)?;
        fs::set_permissions("launcher.new", Permissions::from_mode(0o755))?;
        // Invalidate the comparison before the atomic swap so an interrupted
        // update followed by rollback always signs the right input.
        fs::write("input", [])?;
        fs::rename("launcher.new", launcher)?;
        fs::write("input", input)?;
    }
    let actual = verify(launcher, &expected)?;
    let profile = fs::read_to_string(template)?.replace("@REQUIREMENT@", &actual);
    fs::write("privacy.new", profile)?;
    run("plutil", &["-lint", "privacy.new"])?;
    fs::rename("privacy.new", "privacy.mobileconfig")?;

    // Homebrew or Home Manager may fail before replacing the loaded plists.
    // Keep every still-live generation across retries. Only a successful
    // postActivation can retire commands (see ../../agent-launcher.nix).
    let manifest = Path::new(launcher).with_file_name("commands.json");
    let desired = fs::read(commands)?;
    let mut staged: BTreeSet<Vec<String>> = serde_json::from_slice(&desired)?;
    let count = staged.len();
    if manifest.try_exists()? {
        let previous = fs::read(&manifest)?;
        if previous == desired {
            return Ok(());
        }
        staged.extend(serde_json::from_slice::<Vec<Vec<String>>>(&previous)?);
    }
    let next = if staged.len() == count {
        desired
    } else {
        serde_json::to_vec(&staged)?
    };
    fs::write("commands.new", next)?;
    fs::set_permissions("commands.new", Permissions::from_mode(0o644))?;
    fs::rename("commands.new", manifest)?;
    Ok(())
}
