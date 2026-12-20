use sha2::{Digest, Sha256};
use std::env::{args, var};
use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn field(reader: &str, label: &str) -> Result<String> {
    let output = Command::new(reader)
        .arg(label)
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(format!("Connect could not supply the Apple Business {label}").into());
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(|_| "invalid Apple Business credential encoding")?)
}

fn render(kind: &str, keys: &[&str], secrets: &mut Vec<String>) -> Result<String> {
    let reader = var(format!("AB_{kind}_READER"))?;
    if reader.is_empty() && kind == "BOOTSTRAP" {
        return Ok(String::new());
    }
    let mut profile = fs::read_to_string(var(format!("AB_{kind}_TEMPLATE"))?)?;
    if kind == "BOOTSTRAP" {
        // The wrapper validates both declared origins with the mini's validator.
        // The Access destination comes only from that declaration, never an item.
        profile = profile.replace("@ConnectFallbackHost@", &var("AB_FALLBACK_HOST")?);
        // The signed package names no repository; the mini clones the one
        // declared here. Only a plain HTTPS URL can reach the XML.
        let repository = var("AB_REPOSITORY")?;
        // https://<host>/<path>, matching the mini's valid_repository.
        let valid = repository
            .strip_prefix("https://")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(host, path)| {
                !host.is_empty()
                    && host
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                    && !path.is_empty()
                    && path
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
            });
        if !valid {
            return Err("invalid appleBusiness.bootstrapRepository".into());
        }
        profile = profile.replace("@Repository@", &repository);
    }
    for &key in keys {
        let value = field(&reader, key)?;
        // Accept only the expected wire formats. In particular no XML,
        // placeholders or environment-file newlines can come from an item.
        let valid = match key {
            "ConnectHost" => value == var("AB_CONNECT_HOST")?,
            "VaultID" | "ItemID" => {
                value.len() == 26
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            }
            _ => value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        };
        if !valid {
            return Err(format!("invalid travel configuration field {key}").into());
        }
        profile = profile.replace(&format!("@{key}@"), &value);
        if matches!(
            key,
            "BootstrapToken"
                | "ConnectFallbackClientId"
                | "ConnectFallbackClientSecret"
                | "auth_client_secret"
                | "auth_client_id"
        ) {
            secrets.push(value);
        }
    }
    Ok(profile)
}

// OpenTofu's OperationHuman.EmergencyDumpState writes one standalone
// JSON object to stderr. Keep the original bytes, including profile values,
// separate from diagnostics and from a potentially partial errored.tfstate.
fn preserve_state(stderr: &mut Vec<u8>, destination: &Path) -> Result<()> {
    for (start, byte) in stderr.iter().enumerate() {
        if *byte != b'{' || (start != 0 && stderr[start - 1] != b'\n') {
            continue;
        }
        let mut stream =
            serde_json::Deserializer::from_slice(&stderr[start..]).into_iter::<serde_json::Value>();
        let Some(Ok(value)) = stream.next() else {
            continue;
        };
        if value["version"].is_number()
            && value["serial"].is_number()
            && value["resources"].is_array()
        {
            let end = start + stream.byte_offset();
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(destination)?;
            file.write_all(&stderr[start..end])?;
            file.sync_all()?;
            stderr.drain(start..end);
            break;
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let action = match args.as_slice() {
        ["sync" | "apply"] => "apply",
        ["plan"] => "plan",
        ["destroy"] => "destroy",
        ["import", "axm_configuration.privacy"
        | "axm_configuration.travel[\"bootstrap\"]"
        | "axm_configuration.travel[\"warp\"]"
        | "axm_configuration.travel[\"services\"]"
        | "axm_configuration.travel[\"notifications\"]"
        | "axm_blueprint.mac[0]", _] => "import",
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
    let emergency = directory.join("emergency.tfstate");
    let recovery_error = || {
        format!(
            "Unsaved Apple Business state at {}. Recover with tofu state push against {} before retrying.",
            if emergency.exists() { emergency.display() } else { recovery.display() },
            state.display()
        )
    };
    if emergency.try_exists()? || recovery.try_exists()? {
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
    let targets = fs::read(var("AB_TARGETS")?)?;
    let blueprint = var("AB_BLUEPRINT")?;
    let travel = match blueprint.as_str() {
        "travel" => true,
        "Studio" => false,
        _ => return Err("unknown Apple Business blueprint".into()),
    };
    let mut secrets = Vec::new();
    run.env("TF_VAR_profile", &profile);
    let (bootstrap, warp) = if travel {
        let bootstrap = render(
            "BOOTSTRAP",
            &[
                "ConnectHost",
                "VaultID",
                "ItemID",
                "BootstrapToken",
                "ConnectFallbackClientId",
                "ConnectFallbackClientSecret",
            ],
            &mut secrets,
        )?;
        let warp = render(
            "WARP",
            &["organization", "auth_client_id", "auth_client_secret"],
            &mut secrets,
        )?;
        run.env(
            "TF_VAR_bootstrap",
            if bootstrap.is_empty() {
                ""
            } else {
                "bootstrap.mobileconfig"
            },
        )
        .env("TF_VAR_warp", "warp.mobileconfig");
        (bootstrap, warp)
    } else {
        (String::new(), String::new())
    };

    let receipt = Path::new("applied.sha256");
    let mut digest = None;
    if action == "apply" {
        let mut hash = Sha256::new();
        hash.update(fs::read(&config)?);
        hash.update(fs::read(&profile).map_err(|error| {
            format!("cannot read the generated privacy profile at {profile}: {error}")
        })?);
        hash.update(&targets);
        hash.update(&bootstrap);
        hash.update(&warp);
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

    fs::write(Path::new(&tmp).join("targets.auto.tfvars.json"), targets)?;
    if !bootstrap.is_empty() {
        fs::write(Path::new(&tmp).join("bootstrap.mobileconfig"), bootstrap)?;
    }
    if travel {
        fs::write(Path::new(&tmp).join("warp.mobileconfig"), warp)?;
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
    let reader = var("AB_READER")?;
    let fields = [
        ("AXM_CLIENT_ID", field(&reader, "client_id")?),
        ("AXM_KEY_ID", field(&reader, "key_id")?),
        ("AXM_PRIVATE_KEY", field(&reader, "private_key")?),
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
    let mut result = run.output()?;
    let redact = |bytes: &[u8]| {
        let mut text = String::from_utf8_lossy(bytes).into_owned();
        for secret in &secrets {
            text = text.replace(secret, "[redacted]");
        }
        for (_, secret) in &fields {
            for line in secret.lines().filter(|line| !line.is_empty()) {
                text = text.replace(line, "[redacted]");
            }
        }
        text
    };
    let saved = preserve_state(&mut result.stderr, &emergency);
    let errors = if saved.is_ok() {
        redact(&result.stderr)
    } else {
        String::from("Could not write emergency.tfstate. Suppressing the state dump.\n")
    };
    // Even if the log is full, still move the recovery file.
    let logged = std::io::stderr().write_all(errors.as_bytes());
    let unsaved = Path::new(&tmp).join("errored.tfstate");
    if unsaved.try_exists()? {
        fs::set_permissions(&unsaved, fs::Permissions::from_mode(0o600))?;
        fs::rename(&unsaved, &recovery)?;
    }
    saved?;
    if recovery.try_exists()? || emergency.try_exists()? {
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
                "Verify the Mac targeted by the {blueprint} blueprint has been added to Apple Business and is visible to the API key."
            );
        }
        return Err(format!("tofu {action} failed ({})", result.status).into());
    }
    if let Some(hash) = digest {
        fs::write(receipt, hash)?;
    }
    Ok(())
}
