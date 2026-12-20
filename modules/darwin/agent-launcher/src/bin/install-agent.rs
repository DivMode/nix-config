//! Runs only at activation, in the root-only signing directory with umask 077.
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
    let [_, source, launcher, identifier, template] = args.as_slice() else {
        return Err(io::Error::other(
            "expected source, destination, identifier and profile template",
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
        // All local staff accounts can run jobs with the launcher's grants,
        // while the separate CI runner cannot execute it and only root can replace it.
        run("/usr/sbin/chown", &["root:staff", "launcher.new"])?;
        fs::set_permissions("launcher.new", Permissions::from_mode(0o750))?;
        // Invalidate the comparison before the atomic swap so an interrupted
        // update followed by rollback always signs the right input.
        fs::write("input", [])?;
        fs::rename("launcher.new", launcher)?;
        fs::write("input", input)?;
    }
    let ownership = run("/usr/bin/stat", &["-f", "%Su:%Sg %Mp%Lp", launcher])?;
    if ownership.trim() != "root:staff 0750" {
        return Err(io::Error::other(format!(
            "expected root:staff 0750 on {launcher}, got {ownership}"
        )));
    }
    let actual = verify(launcher, &expected)?;
    let profile = fs::read_to_string(template)?.replace("@REQUIREMENT@", &actual);
    fs::write("privacy.new", profile)?;
    run("plutil", &["-lint", "privacy.new"])?;
    fs::rename("privacy.new", "privacy.mobileconfig")?;

    Ok(())
}
