use sha2::{Digest, Sha256};
use std::env::{args, var};
use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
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
    let action = match args.as_slice() {
        ["sync" | "apply"] => "apply",
        ["plan"] => "plan",
        ["destroy"] => "destroy",
        ["import", "axm_configuration.privacy" | "axm_blueprint.mac", _] => "import",
        _ => {
            return Err(
                "usage: nix-config-apple-business plan|apply|destroy | import ADDRESS ID".into(),
            )
        }
    };

    // Serialize the hash check and update too, beyond OpenTofu's state lock.
    let directory = std::env::current_dir()?;
    let lock = File::create("sync.lock")?;
    lock.try_lock()
        .map_err(|_| "another Apple Business sync is running")?;
    let tmp = var("TMPDIR")?;
    let tofu = var("AB_TOFU")?;
    let config = var("AB_MAIN")?;
    let profile = var("AB_PROFILE")?;
    let state = directory.join("terraform.tfstate");
    let recovery = directory.join("errored.tfstate");
    let recovery_error = || {
        format!(
            "Unsaved Apple Business state at {}. Recover with tofu state push against {} before retrying.",
            recovery.display(),
            state.display()
        )
    };
    if recovery.try_exists()? {
        return Err(recovery_error().into());
    }
    let pending = Path::new("apply.pending");
    let was_pending = pending.try_exists()?;
    if was_pending && args[0] == "sync" {
        return Err("Unfinished apply. Check the log for unsaved state and review a manual plan before applying.".into());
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
    let serial = serial()?;
    run.env("TF_VAR_profile", &profile)
        .env("TF_VAR_serial", &serial);

    let receipt = Path::new("applied.sha256");
    let mut digest = None;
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
            && state.try_exists()?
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

    fs::copy(config, Path::new(&tmp).join("main.tf.json"))?;
    let backend = format!("-backend-config=path={}", state.display());
    let init = command()
        .args(["init", "-input=false", "-no-color", &backend])
        .output()?;
    std::io::stderr().write_all(&init.stderr)?;
    if !init.status.success() {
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
    let applying = matches!(action, "apply" | "destroy");
    if applying {
        run.arg("-auto-approve");
        // Reserve this before making changes. A full disk may prevent
        // OpenTofu from creating even its emergency state file.
        File::create(pending)?;
    } else if action == "import" {
        run.args(&args[1..]);
    }
    let result = run.output()?;
    let redact = |bytes: &[u8]| {
        let mut text = String::from_utf8_lossy(bytes).into_owned();
        for (_, secret) in &fields {
            for line in secret.lines().filter(|line| !line.is_empty()) {
                text = text.replace(line, "[redacted]");
            }
        }
        text
    };
    // OpenTofu 1.11.14 internal/backend/local/backend_apply.go:331-365
    // can dump the only complete state to stderr even when a partial
    // errored.tfstate exists. Log it before attempting any file operations.
    let errors = redact(&result.stderr);
    // Even if the log is full, still move the recovery file.
    let logged = std::io::stderr().write_all(errors.as_bytes());
    let unsaved = Path::new(&tmp).join("errored.tfstate");
    if unsaved.try_exists()? {
        fs::set_permissions(&unsaved, fs::Permissions::from_mode(0o600))?;
        fs::rename(&unsaved, &recovery)?;
        if applying {
            fs::remove_file(pending)?;
        }
        return Err(recovery_error().into());
    }
    logged?;
    if args[0] != "sync" {
        print!("{}", redact(&result.stdout));
    }
    if applying {
        // internal/command/views/hook_ui.go emits Creating... before the
        // POST. A failed read afterwards may leave no resource ID in state.
        let started_create = String::from_utf8_lossy(&result.stdout)
            .lines()
            .any(|line| line.starts_with("axm_") && line.contains(": Creating..."));
        if result.status.success()
            || !(was_pending || started_create || errors.contains("Failed to save state"))
        {
            fs::remove_file(pending)?;
        }
    }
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
