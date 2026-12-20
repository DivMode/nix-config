use crate::{Result, digest, lock, matches, prepare, profiles, run, save};
use serde_json::Value;
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

fn udid() -> Result<String> {
    let hardware: Value = serde_json::from_slice(&run(
        "/usr/sbin/system_profiler",
        &["SPHardwareDataType", "-json"],
        &[],
    )?)?;
    let id = hardware["SPHardwareDataType"][0]["provisioning_UDID"]
        .as_str()
        .ok_or("missing provisioning UDID")?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err("invalid provisioning UDID".into());
    }
    Ok(id.to_owned())
}

fn enrolled() -> Result<bool> {
    let status = run("/usr/bin/profiles", &["status", "-type", "enrollment"], &[])?;
    Ok(String::from_utf8(status)?
        .lines()
        .any(|line| line.trim().starts_with("MDM enrollment: Yes")))
}

fn wait_for_service(http: SocketAddr, tls: SocketAddr) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    // The TLS listener may be up before its target is accepting requests.
    while [http, tls]
        .iter()
        .any(|address| TcpStream::connect_timeout(address, Duration::from_millis(200)).is_err())
    {
        if Instant::now() >= deadline {
            return Err("local MDM did not start within five seconds".into());
        }
        thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

fn api(address: SocketAddr, endpoint: &str, body: Option<&[u8]>) -> Result<Value> {
    let key = fs::read_to_string("api-key")?;
    let mut config = format!("user = \"nanomdm:{}\"\n", key.trim());
    if let Some(bytes) = body {
        save("request.body", bytes)?;
        config.push_str("request = PUT\ndata-binary = @request.body\n");
    }
    let response = run(
        "/usr/bin/curl",
        &[
            "-q",
            "--silent",
            "--show-error",
            "--fail",
            "--max-time",
            "20",
            "--noproxy",
            "*",
            "--cacert",
            "ca.pem",
            "--config",
            "-",
            &format!("https://{address}/v1/{endpoint}"),
        ],
        config.as_bytes(),
    );
    if body.is_some() {
        fs::remove_file("request.body")?;
    }
    Ok(serde_json::from_slice(&response?)?)
}

fn upload_if_changed(address: SocketAddr, cert: &[u8]) -> Result<()> {
    let mut pair = cert.to_vec();
    pair.extend(fs::read("push.key")?);
    let hash = digest(&pair)?;
    if !matches("uploaded.sha256", &hash)? {
        let topic = prepare::topic(cert)?;
        let response = api(address, "pushcert", Some(&pair))?;
        if response["topic"] != topic {
            return Err("push upload returned a different topic".into());
        }
        save("uploaded.sha256", &hash)?;
    }
    Ok(())
}

fn queued(result: &Value, udid: &str, uuid: &str) -> bool {
    result["command_uuid"] == uuid
        && result["request_type"] == "InstallProfile"
        && result["no_push"] == true
        && result["command_error"].is_null()
        && result["status"][udid]["command_error"].is_null()
}

fn this_device(checkin: &Value, id: &str) -> bool {
    checkin["udid"] == id && checkin["ids"]["type"] == "Device"
}

fn forget() -> Result<()> {
    if Path::new("delivered.sha256").try_exists()? {
        fs::remove_file("delivered.sha256")?;
    }
    Ok(())
}

// Removing enrollment removes its managed profiles. An identical profile
// still needs to be installed once if the owner enrolls the Mac again.
pub fn checkout(checkin: &Value) -> Result<()> {
    let _lock = lock()?;
    if this_device(checkin, &udid()?) {
        forget()?;
    }
    Ok(())
}

// NanoMDM storage/kv/queue.go drops a command on any terminal response, so
// an Error for the recorded InstallProfile must allow the next activation or
// token update to queue it again. Pending and NotNow commands stay queued.
pub fn failed(report: &Value) -> Result<()> {
    let _lock = lock()?;
    let command = report["command_uuid"].as_str().unwrap_or_default();
    if !command.is_empty()
        && matches("delivered.command", command.as_bytes())?
        && this_device(report, &udid()?)
    {
        forget()?;
    }
    Ok(())
}

pub fn sync(args: &[String], checkin: Option<&Value>) -> Result<()> {
    let [http, tls, privacy] = args else {
        return Err("expected local HTTP and TLS addresses and privacy profile".into());
    };
    let _lock = lock()?;
    if !Path::new("push.pem").try_exists()? {
        return Ok(());
    }
    let address = tls.parse::<SocketAddr>()?;
    let http = http.parse::<SocketAddr>()?;
    if !address.ip().is_loopback() || !http.ip().is_loopback() {
        return Err("local MDM requires loopback".into());
    }
    let id = udid()?;
    if checkin.is_some_and(|c| !this_device(c, &id)) {
        return Ok(());
    }
    // NanoMDM resets the tally and clears the queue on Authenticate, so tally
    // 1 is a new enrollment with no profile from us even if CheckOut was lost.
    if checkin.is_some_and(|c| c["token_update_tally"] == 1) {
        forget()?;
    }
    wait_for_service(http, address)?;
    upload_if_changed(address, &fs::read("push.pem")?)?;
    if checkin.is_none() && !enrolled()? {
        return Ok(());
    }
    let bytes = fs::read(privacy)?;
    let hash = digest(&bytes)?;
    if matches("delivered.sha256", &hash)? {
        return Ok(());
    }
    let uuid = String::from_utf8(run("/usr/bin/uuidgen", &[], &[])?)?;
    let uuid = uuid.trim();
    let command = profiles::install(uuid, bytes)?;
    // NanoMDM api/api.go returns 500 for a push failure even if enqueue
    // succeeded. Separate the calls so an expired certificate or a timeout
    // can never turn a notification failure into duplicate commands.
    let response = api(address, &format!("enqueue/{id}?nopush=1"), Some(&command))?;
    if !queued(&response, &id, uuid) {
        return Err("NanoMDM did not confirm enqueue".into());
    }
    save("delivered.command", uuid.as_bytes())?;
    save("delivered.sha256", &hash)?;
    eprintln!("nix-mdm: enqueued InstallProfile {uuid}");
    let push = api(address, &format!("push/{id}"), None);
    if !push.is_ok_and(|r| {
        r["push_error"].is_null()
            && r["status"][&id]["push_error"].is_null()
            && r["status"][&id]["push_result"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
    }) {
        eprintln!(
            "warning: nix-mdm push failed, InstallProfile {uuid} remains queued for check-in"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accept_enqueue_without_a_push_but_reject_command_errors() {
        let mut response =
            json!({"command_uuid":"a", "request_type":"InstallProfile","no_push":true});
        assert!(queued(&response, "mac", "a"));
        assert!(!queued(&response, "mac", "other"));
        response["status"]["mac"]["command_error"] = json!("unknown device");
        assert!(!queued(&response, "mac", "a"));
    }
}
