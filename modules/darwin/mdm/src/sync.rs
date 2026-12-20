use crate::{Result, digest, lock, matches, prepare, profiles, run, save, uuid_shaped};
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
    // macOS reports the hardware UUID as its MDM UDID and the provisioning
    // UDID separately: on this Mac `mdmclient QueryDeviceInformation` UDID
    // equals platform_UUID and ProvisioningUDID equals provisioning_UDID
    // (compared 2026-12-19). NanoMDM keys the device channel by UDID.
    let id = hardware["SPHardwareDataType"][0]["platform_UUID"]
        .as_str()
        .ok_or("missing hardware UUID")?;
    if !uuid_shaped(id) {
        return Err("invalid hardware UUID".into());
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

// macOS's own list of installed profiles is the record of delivery. The
// profile's PayloadUUID is derived from its bytes (profiles::versioned), so
// a matching profileUUID means this exact policy is installed.
fn installed(uuid: &str) -> Result<bool> {
    let list = String::from_utf8(run(
        "/usr/bin/profiles",
        &["show", "-type", "configuration"],
        &[],
    )?)?;
    Ok(list.lines().any(|line| {
        line.split_once("attribute: profileUUID: ")
            .is_some_and(|(_, value)| value.trim().eq_ignore_ascii_case(uuid))
    }))
}

fn boot() -> Result<String> {
    Ok(String::from_utf8(run(
        "/usr/sbin/sysctl",
        &["-n", "kern.bootsessionuuid"],
        &[],
    )?)?
    .trim()
    .to_owned())
}

// `queued` holds "<profile UUID> <boot session> <command UUID> <attempt>"
// for the last InstallProfile queued. Without push, the device fetches
// queued commands at its next check-in, at the latest the next restart, so
// one copy per profile and boot is enough; a restart allows another.
struct Queued {
    profile: String,
    boot: String,
    command: String,
    attempt: u8,
}

fn read_queued() -> Result<Option<Queued>> {
    if !Path::new("queued").try_exists()? {
        return Ok(None);
    }
    let text = fs::read_to_string("queued")?;
    let mut fields = text.split(' ');
    let mut next = || fields.next().unwrap_or_default().to_owned();
    Ok(Some(Queued {
        profile: next(),
        boot: next(),
        command: next(),
        attempt: next().parse().unwrap_or(1),
    }))
}

fn reset() -> Result<()> {
    if Path::new("queued").try_exists()? {
        fs::remove_file("queued")?;
    }
    Ok(())
}

// Removing enrollment removes its managed profiles and NanoMDM's
// Authenticate clears the queue, so nothing queued before still counts.
pub fn checkout(checkin: &Value) -> Result<()> {
    let _lock = lock()?;
    if this_device(checkin, &udid()?) {
        reset()?;
    }
    Ok(())
}

// Any installed profile may be outdated: NanoMDM offers a NotNow command
// again after later ones (storage/kv/queue.go, service/nanomdm/service.go),
// and a policy can be reverted while an older command is still queued. So
// every acknowledgement re-checks the installed profile, and may queue the
// current one once more per version and boot. An Error for the recorded
// command lets the next activation or token update retry. Neither loops.
pub fn report(args: &[String], report: &Value) -> Result<()> {
    let status = report["status"].as_str().unwrap_or_default();
    let command = report["command_uuid"].as_str().unwrap_or_default();
    if !matches!(status, "Acknowledged" | "Error") || !uuid_shaped(command) {
        return Ok(());
    }
    if status == "Acknowledged" {
        return sync_with(args, Some(report), true);
    }
    let _lock = lock()?;
    if read_queued()?.is_some_and(|q| q.command == command) && this_device(report, &udid()?) {
        reset()?;
    }
    Ok(())
}

// Which attempt to queue for `profile`, or None to queue nothing.
fn plan(
    installed: bool,
    previous: Option<&Queued>,
    profile: &str,
    boot: &str,
    requeue: bool,
) -> Option<u8> {
    match previous {
        // The last queued command carries another version. It may still be
        // pending and would replace this one, even if this one is installed
        // (a policy reverted before check-in), so queue this one behind it.
        Some(q) if q.profile != profile => Some(1),
        _ if installed => None,
        Some(q) if q.boot == boot => (requeue && q.attempt < 2).then_some(q.attempt + 1),
        _ => Some(1),
    }
}

pub fn sync(args: &[String], checkin: Option<&Value>) -> Result<()> {
    sync_with(args, checkin, false)
}

fn sync_with(args: &[String], checkin: Option<&Value>, requeue: bool) -> Result<()> {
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
        reset()?;
    }
    wait_for_service(http, address)?;
    upload_if_changed(address, &fs::read("push.pem")?)?;
    if checkin.is_none() && !enrolled()? {
        return Ok(());
    }
    let (profile_uuid, profile) = profiles::versioned(&fs::read(privacy)?)?;
    let installed = installed(&profile_uuid)?;
    let boot = boot()?;
    let plan = plan(
        installed,
        read_queued()?.as_ref(),
        &profile_uuid,
        &boot,
        requeue,
    );
    if plan.is_none() && installed {
        return Ok(());
    }
    if let Some(attempt) = plan {
        let uuid = String::from_utf8(run("/usr/bin/uuidgen", &[], &[])?)?;
        let uuid = uuid.trim();
        let command = profiles::install(uuid, profile)?;
        // NanoMDM api/api.go returns 500 for a push failure even if enqueue
        // succeeded. Separate the calls so an expired certificate or a
        // timeout can never turn a notification failure into duplicates.
        let response = api(address, &format!("enqueue/{id}?nopush=1"), Some(&command))?;
        if !queued(&response, &id, uuid) {
            return Err("NanoMDM did not confirm enqueue".into());
        }
        save(
            "queued",
            format!("{profile_uuid} {boot} {uuid} {attempt}").as_bytes(),
        )?;
        eprintln!("nix-mdm: enqueued InstallProfile {uuid}");
    }
    // Also after a push certificate renewal: wake the device for whatever
    // is still queued.
    let push = api(address, &format!("push/{id}"), None);
    if !push.is_ok_and(|r| {
        r["push_error"].is_null()
            && r["status"][&id]["push_error"].is_null()
            && r["status"][&id]["push_result"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
    }) {
        eprintln!("warning: nix-mdm push failed, the profile stays queued for check-in");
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

    #[test]
    fn plan_queues_each_version_once_per_boot_and_follows_rollbacks() {
        let queued = |profile: &str, boot: &str, attempt| Queued {
            profile: profile.into(),
            boot: boot.into(),
            command: "C".into(),
            attempt,
        };
        let a = queued("A", "boot", 1);
        // Installed and nothing else queued: done.
        assert_eq!(plan(true, None, "A", "boot", false), None);
        assert_eq!(plan(true, Some(&a), "A", "boot", true), None);
        // A installed, B queued, policy reverted to A before check-in:
        // B would replace A, so A is queued behind it.
        assert_eq!(
            plan(true, Some(&queued("B", "boot", 1)), "A", "boot", false),
            Some(1)
        );
        // Missing: queue once per boot, one extra after an acknowledgement.
        assert_eq!(plan(false, None, "A", "boot", false), Some(1));
        assert_eq!(plan(false, Some(&a), "A", "boot", false), None);
        assert_eq!(plan(false, Some(&a), "A", "boot", true), Some(2));
        assert_eq!(
            plan(false, Some(&queued("A", "boot", 2)), "A", "boot", true),
            None
        );
        // A restart allows another copy.
        assert_eq!(
            plan(false, Some(&queued("A", "old", 2)), "A", "boot", false),
            Some(1)
        );
    }
}
