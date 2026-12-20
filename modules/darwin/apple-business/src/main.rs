use sha2::{Digest, Sha256};
use std::env::{args, var};
use std::error::Error;
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn serial() -> Result<String> {
    let output = Command::new("ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()?;
    if output.status.success() {
        for line in String::from_utf8(output.stdout)?.lines() {
            if let Some((_, value)) = line.split_once("\"IOPlatformSerialNumber\" = ") {
                let value = value.trim().trim_matches('"');
                if !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Ok(value.to_owned());
                }
            }
        }
    }
    Err("cannot read this Mac's IOPlatformSerialNumber from ioreg".into())
}

fn field(label: &str) -> Result<String> {
    let output = Command::new(var("AB_READER")?)
        .arg(label)
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(format!("Connect could not supply the Apple Business {label}").into());
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(|_| "invalid Apple Business credential encoding")?)
}

fn main() -> Result<()> {
    let args: Vec<_> = args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let (action, probe) = match args.as_slice() {
        ["sync" | "apply"] => ("apply", None),
        ["plan"] => ("plan", None),
        ["destroy"] => ("destroy", None),
        ["import", "axm_configuration.privacy" | "axm_blueprint.mac", _] => ("import", None),
        ["test-apply", path] => ("apply", Some(*path)),
        ["test-destroy", path] => ("destroy", Some(*path)),
        _ => return Err("usage: nix-config-apple-business plan|apply|destroy | import ADDRESS ID | test-apply|test-destroy /absolute/profile".into()),
    };

    // Serialize the hash check and update too, beyond OpenTofu's state lock.
    let directory = std::env::current_dir()?;
    let lock = File::create("sync.lock")?;
    lock.try_lock()
        .map_err(|_| "another Apple Business sync is running")?;
    let tmp = var("TMPDIR")?;
    let tofu = var("AB_TOFU")?;
    let (config, profile, state) = match probe {
        Some(path) if Path::new(path).is_absolute() => {
            (var("AB_PROBE")?, path.to_owned(), "test.tfstate")
        }
        Some(_) => return Err("the test profile path must be absolute".into()),
        None => (var("AB_MAIN")?, var("AB_PROFILE")?, "terraform.tfstate"),
    };
    // Keep the probe and the deployment on distinct recovery paths, even
    // when a manual probe runs in the deployment directory.
    let recovery = directory.join(if probe.is_some() {
        "test-errored.tfstate"
    } else {
        "errored.tfstate"
    });
    let recovery_error = || {
        format!(
            "Unsaved Apple Business state at {}. Recover with tofu state push against {} before retrying.",
            recovery.display(),
            directory.join(state).display()
        )
    };
    if recovery.try_exists()? {
        return Err(recovery_error().into());
    }
    // No inherited CLI arguments, debug logs, workspaces or provider settings.
    let command = || {
        let mut cmd = Command::new(&tofu);
        cmd.current_dir(&tmp)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &tmp)
            .env("TMPDIR", &tmp)
            .env("TF_IN_AUTOMATION", "1");
        cmd
    };
    let mut run = command();
    run.env("TF_VAR_profile", &profile);

    let receipt = Path::new("applied.sha256");
    let mut digest = None;
    if probe.is_none() {
        let serial = serial()?;
        run.env("TF_VAR_serial", &serial);
        if action == "apply" {
            let mut hash = Sha256::new();
            hash.update(fs::read(&config)?);
            hash.update(fs::read(&profile).map_err(|error| {
                format!("cannot read the generated privacy profile at {profile}: {error}")
            })?);
            hash.update(serial);
            hash.update(&tofu);
            hash.update(var("AB_PROVIDER")?);
            let wanted = format!("{:x}\n", hash.finalize());
            // Lost state needs a new plan so the exact-name imports run.
            if args[0] == "sync"
                && Path::new(state).try_exists()?
                && receipt.try_exists()?
                && fs::read_to_string(receipt)? == wanted
            {
                return Ok(());
            }
            digest = Some(wanted);
        }
        // A partial apply or a manual destroy/import invalidates the old
        // result even when the next generation rolls back to its inputs.
        if action != "plan" && receipt.try_exists()? {
            fs::remove_file(receipt)?;
        }
    }

    fs::copy(config, Path::new(&tmp).join("main.tf.json"))?;
    let backend = format!("-backend-config=path={}", directory.join(state).display());
    let init = command()
        .args(["init", "-input=false", "-no-color", &backend])
        .output()?;
    if !init.status.success() {
        eprint!("{}", String::from_utf8_lossy(&init.stderr));
        return Err("offline tofu init failed".into());
    }

    // docs/index.md, internal/provider/provider.go:54-58. Load only after
    // the gate and offline init. Never export credentials to other commands.
    let fields = [
        ("AXM_CLIENT_ID", field("client_id")?),
        ("AXM_KEY_ID", field("key_id")?),
        ("AXM_PRIVATE_KEY", field("private_key")?),
    ];
    run.envs(fields.iter().map(|(key, value)| (key, value)))
        .env("AXM_SCOPE", var("AB_SCOPE")?)
        .args([action, "-input=false", "-no-color"]);
    if matches!(action, "apply" | "destroy") {
        run.arg("-auto-approve");
    } else if action == "import" {
        run.args(&args[1..]);
    }
    let result = run.output();
    // OpenTofu 1.11.14 internal/backend/local/backend_apply.go writes the
    // only updated state here when the backend write fails. The run
    // directory is on the same filesystem, so this move is atomic.
    let unsaved = Path::new(&tmp).join("errored.tfstate");
    if unsaved.try_exists()? {
        fs::set_permissions(&unsaved, fs::Permissions::from_mode(0o600))?;
        fs::rename(&unsaved, &recovery)?;
        return Err(recovery_error().into());
    }
    let result = result?;
    let redact = |bytes: &[u8]| {
        let mut text = String::from_utf8_lossy(bytes).into_owned();
        for (_, secret) in &fields {
            for line in secret.lines().filter(|line| !line.is_empty()) {
                text = text.replace(line, "[redacted]");
            }
        }
        text
    };
    if args[0] != "sync" {
        print!("{}", redact(&result.stdout));
    }
    let errors = redact(&result.stderr);
    eprint!("{errors}");
    if !result.status.success() {
        if errors.contains("Unable to Read Organization Device") {
            eprintln!(
                "Verify this Mac has been added to Apple Business and is visible to the API key."
            );
        }
        return Err(format!("tofu {action} failed ({})", result.status).into());
    }
    if let Some(hash) = digest {
        fs::write(receipt, hash)?;
    }
    Ok(())
}
