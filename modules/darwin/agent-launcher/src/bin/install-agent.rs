//! Install from the root-only signing directory, issue a separate travel
//! identity, or sign the setup package's copy with it.
use std::env;
use std::fs::{self, Permissions};
use std::io;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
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

fn generate(key: &str, certificate: &str) -> io::Result<()> {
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
            key,
            "-out",
            certificate,
        ],
    )?;
    Ok(())
}

fn issue(vault: &str, title: &str) -> io::Result<()> {
    // put is an upsert. Refuse even an ambiguous title before generating
    // anything: reissuing would invalidate existing travel privacy grants.
    if !run("nix-config-connect-item", &["find", title])?
        .trim()
        .is_empty()
    {
        return Err(io::Error::other("a matching Connect item already exists"));
    }
    let tmp = run("/usr/bin/mktemp", &["-d"])?;
    let dir = Path::new(tmp.trim_end());
    let result = (|| {
        env::set_current_dir(dir)?;
        generate("key.pem", "certificate.pem")?;
        let json = run(
            "jq",
            &[
                "-n",
                "--rawfile",
                "key",
                "key.pem",
                "--rawfile",
                "cert",
                "certificate.pem",
                r#"{fields:[{label:"certificate",value:$cert},{label:"private_key",value:$key}]}"#,
            ],
        )?;
        fs::File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open("item.json")?
            .write_all(json.as_bytes())?;
        run(
            "nix-config-connect-item",
            &["put", vault, title, "item.json"],
        )?;
        Ok(())
    })();
    fs::remove_dir_all(dir)?;
    result
}

fn check_certificate(certificate: &str) -> io::Result<()> {
    let fingerprint = |path: &str| {
        run(
            "openssl",
            &["x509", "-in", path, "-noout", "-fingerprint", "-sha256"],
        )
    };
    if fingerprint("identity.pem")? != fingerprint(certificate)? {
        return Err(io::Error::other(
            "launcher identity.pem does not match the managed travel certificate",
        ));
    }
    Ok(())
}

fn requirement(identifier: &str) -> io::Result<String> {
    // One atomic PEM file avoids replacing a grant on an interrupted first run.
    if !Path::new("identity.pem").try_exists()? {
        generate("identity.new", "identity.new")?;
        fs::rename("identity.new", "identity.pem")?;
    }
    fs::set_permissions("identity.pem", Permissions::from_mode(0o600))?;
    certificate_requirement(identifier, "identity.pem")
}

fn certificate_requirement(identifier: &str, certificate: &str) -> io::Result<String> {
    // Apple's certificate leaf syntax takes the SHA-1 fingerprint of the
    // certificate. rcodesign signs the code itself with SHA-256.
    let output = run(
        "openssl",
        &[
            "x509",
            "-in",
            certificate,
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

fn compile_requirement(expected: &str) -> io::Result<()> {
    run(
        "csreq",
        &["-r", &format!("={expected}"), "-b", "requirement"],
    )?;
    Ok(())
}

/// Sign `source` with identity.pem as `output` and verify the result.
fn sign(source: &str, identifier: &str, output: &str, expected: &str) -> io::Result<()> {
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
            output,
        ],
    )?;
    verify(output, expected)?;
    Ok(())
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
    match args.as_slice() {
        [_, action, vault, title] if action == "issue" => return issue(vault, title),
        [_, action, certificate] if action == "check-certificate" => {
            return check_certificate(certificate)
        }
        [_, action, certificate, identifier, settings] if action == "check-delivery" => {
            let expected = certificate_requirement(identifier, certificate)?;
            let installed = run(
                "/usr/bin/plutil",
                &[
                    "-extract",
                    "LauncherRequirement",
                    "raw",
                    "-expect",
                    "string",
                    "-o",
                    "-",
                    settings,
                ],
            )?;
            if installed.trim_end() != expected {
                return Err(io::Error::other(
                    "travel privacy profile does not match the launcher certificate",
                ));
            }
            return Ok(());
        }
        [_, action, source, identifier, output] if action == "sign" => {
            let expected = requirement(identifier)?;
            compile_requirement(&expected)?;
            return sign(source, identifier, output, &expected);
        }
        _ => {}
    }
    let [_, source, launcher, identifier, template] = args.as_slice() else {
        return Err(io::Error::other(
            "expected source, destination, identifier and profile template",
        ));
    };
    let expected = requirement(identifier)?;
    compile_requirement(&expected)?;
    // Compare the unsigned input bytes. Signing changes the Mach-O itself,
    // including the signing time, even if the input is identical.
    let input = fs::read(source)?;
    if fs::read("input").ok().as_ref() != Some(&input)
        || !Path::new(launcher).try_exists()?
        || verify(launcher, &expected).is_err()
    {
        sign(source, identifier, "launcher.new", &expected)?;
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
