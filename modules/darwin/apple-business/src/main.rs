use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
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
        let field = if label.starts_with("op://") {
            "travel token"
        } else {
            label
        };
        return Err(format!("Connect could not supply the Apple Business {field}").into());
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(|_| "invalid Apple Business credential encoding")?)
}

// Compare only the JWT ID of the exact credential about to be delivered.
// This excludes a copy of the Studio token. Connect authenticates the
// travel credential when the Mac fetches its own item during setup.
fn check_travel_token(token: &str, report: &str) -> Result<()> {
    let valid_id = |id: &&str| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    };
    let mut active = report.lines().filter_map(|l| l.strip_prefix("in use:"));
    let studio = active
        .next()
        .and_then(|l| l.split_whitespace().next())
        .and_then(|f| f.strip_prefix("jti="))
        .filter(valid_id)
        .filter(|_| active.next().is_none())
        .ok_or("cannot establish the Studio token identity")?;
    let payload = token
        .split('.')
        .nth(1)
        .and_then(|part| URL_SAFE_NO_PAD.decode(part).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .ok_or("invalid travel token payload")?;
    let travel = payload["jti"]
        .as_str()
        .filter(valid_id)
        .ok_or("invalid travel token identity")?;
    if travel == studio {
        return Err("Refusing to use the Studio token identity for travel enrollment".into());
    }
    Ok(())
}

fn render_travel(secrets: &mut Vec<String>) -> Result<String> {
    let reader = var("AB_BOOTSTRAP_READER")?;
    let warp = var("AB_WARP_READER")?;
    let mut profile = fs::read_to_string(var("AB_PRIVACY_TEMPLATE")?)?
        .replace("@REQUIREMENT@", &var("AB_REQUIREMENT")?);
    // The wrapper validates both declared origins with the travel Mac's validator.
    // The Access destination comes only from that declaration, never an item.
    profile = profile.replace("@ConnectFallbackHost@", &var("AB_FALLBACK_HOST")?);
    // The signed package names no repository; the travel Mac clones the one
    // declared here. Only a plain HTTPS URL can reach the XML.
    let repository = var("AB_REPOSITORY")?;
    // https://<host>/<path>, matching the travel Mac's valid_repository.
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
    // The enrollment item supplies the two IDs, never the credential itself.
    let vault = field(&reader, "VaultID")?;
    let item = field(&reader, "ItemID")?;
    for id in [&vault, &item] {
        if id.len() != 26
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err("invalid travel token reference".into());
        }
    }
    if item == var("AB_STUDIO_TOKEN_ITEM")? {
        return Err("Refusing to use the Studio token item for travel enrollment".into());
    }
    let token = field(&reader, &format!("op://{vault}/{item}/access-token"))?;
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("invalid travel token format".into());
    }
    check_travel_token(&token, &field(&reader, "StudioTokenIds")?)?;
    profile = profile
        .replace("@VaultID@", &vault)
        .replace("@ItemID@", &item)
        .replace("@TravelToken@", &token);
    secrets.push(token);
    for (source, key) in [
        (&reader, "ConnectHost"),
        (&reader, "ConnectFallbackClientId"),
        (&reader, "ConnectFallbackClientSecret"),
        (&warp, "organization"),
        (&warp, "auth_client_id"),
        (&warp, "auth_client_secret"),
    ] {
        let value = field(source, key)?;
        // Accept only the expected wire formats. In particular no XML,
        // placeholders or environment-file newlines can come from an item.
        let valid = match key {
            "ConnectHost" => value == var("AB_CONNECT_HOST")?,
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
            "ConnectFallbackClientId"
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
    let [action @ ("plan" | "apply" | "hold" | "status")] = args.as_slice() else {
        return Err("expected plan, apply, hold or status".into());
    };
    let status = *action == "status";
    if matches!(*action, "hold" | "status") && var("AB_BLUEPRINT")? != "travel" {
        return Err(format!("{action} is only for the travel list").into());
    }
    let directory = std::env::current_dir()?;
    let lock = File::create("sync.lock")?;
    lock.try_lock()
        .map_err(|_| "another Apple Business sync is running")?;
    let tmp = var("TMPDIR")?;
    let tofu = var("AB_TOFU")?;
    let config = var(if status { "AB_STATUS" } else { "AB_MAIN" })?;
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
    let blueprint = var("AB_BLUEPRINT")?;
    let travel = match blueprint.as_str() {
        "travel" => true,
        "Studio" => false,
        _ => return Err("unknown Apple Business blueprint".into()),
    };
    let mut secrets = Vec::new();
    if !status {
        let profile = if travel {
            let path = Path::new(&tmp).join("travel.mobileconfig");
            fs::write(&path, render_travel(&mut secrets)?)?;
            path
        } else {
            var("AB_PROFILE")?.into()
        };
        run.env("TF_VAR_profile", profile);
    }
    fs::copy(config, Path::new(&tmp).join("main.tf.json"))?;
    // status reads Apple's records only. Keep it away from the real state.
    let backend = format!(
        "-backend-config=path={}",
        if status { Path::new(&tmp).join("status.tfstate") } else { state.clone() }.display()
    );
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
        .args([
            if status { "plan" } else if *action == "hold" { "apply" } else { action },
            "-input=false",
            "-no-color",
        ]);
    if *action == "hold" {
        run.env("TF_VAR_hold", "true");
    }
    if matches!(*action, "apply" | "hold") {
        run.arg("-auto-approve");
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
        return Err(recovery_error().into());
    }
    logged?;
    let output = redact(&result.stdout);
    if status {
        // Before its outputs OpenTofu names every device it reads, and prints
        // Apple's whole log because a check block reads it.
        let start = output
            .find("Changes to Outputs:")
            .ok_or("Apple Business returned no records")?;
        print!("{}", &output[start..]);
    } else {
        print!("{output}");
    }
    if !result.status.success() {
        return Err(format!("tofu {action} failed ({})", result.status).into());
    }
    if *action == "hold" {
        println!("The installer and Xcode are off the list. Run apply now to add them again.");
    }
    Ok(())
}
