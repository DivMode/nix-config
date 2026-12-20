use crate::{Result, digest};
use plist::{Dictionary, Value};

fn xml(value: Value) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    value.to_writer_xml(&mut bytes)?;
    Ok(bytes)
}

fn payload(kind: &str, uuid: &str, name: &str) -> Dictionary {
    Dictionary::from_iter([
        ("PayloadType", Value::from(kind)),
        (
            "PayloadIdentifier",
            format!("org.nix-config.mdm.{name}").into(),
        ),
        ("PayloadVersion", 1.into()),
        ("PayloadUUID", uuid.into()),
    ])
}

pub fn enrollment(
    server: &str,
    topic: &str,
    ca_der: Vec<u8>,
    identity: Vec<u8>,
    password: &str,
) -> Result<Vec<u8>> {
    const DEVICE: &str = "74AA36CB-C39C-488E-BDDC-FA178822C0F1";
    let mut ca = payload(
        "com.apple.security.root",
        "6254F5E1-C75A-45F9-B890-849055009CA3",
        "ca",
    );
    ca.insert("PayloadContent".into(), Value::Data(ca_der));
    let mut client = payload("com.apple.security.pkcs12", DEVICE, "device");
    client.insert("PayloadContent".into(), Value::Data(identity));
    client.insert("Password".into(), password.into());
    client.insert("KeyIsExtractable".into(), false.into());
    let mut mdm = payload(
        "com.apple.mdm",
        "77E1D170-5D23-4980-A97F-A63867928981",
        "management",
    );
    // apple/device-management, release 4247d808 (2026-12-17), com.apple.mdm.yaml:
    // 1/2 inspect and install/remove configuration profiles, 4 lock and remove
    // the passcode, 8 erase, 16/32 query device and network information,
    // 64/128 inspect and install/remove provisioning profiles, 256 inspect apps,
    // 512/1024 query restrictions and security, 2048 change settings, 4096 manage apps.
    // The owner chose full rights on 2026-12-19. A later update cannot add rights.
    const INSPECT_PROFILES: u32 = 1;
    const INSTALL_REMOVE_PROFILES: u32 = 2;
    const LOCK_AND_REMOVE_PASSCODE: u32 = 4;
    const ERASE_DEVICE: u32 = 8;
    const QUERY_DEVICE_INFO: u32 = 16;
    const QUERY_NETWORK_INFO: u32 = 32;
    const INSPECT_PROVISIONING_PROFILES: u32 = 64;
    const INSTALL_REMOVE_PROVISIONING_PROFILES: u32 = 128;
    const INSPECT_INSTALLED_APPS: u32 = 256;
    const QUERY_RESTRICTIONS: u32 = 512;
    const QUERY_SECURITY: u32 = 1024;
    const CHANGE_SETTINGS: u32 = 2048;
    const MANAGE_APPS: u32 = 4096;
    let access_rights = INSPECT_PROFILES
        | INSTALL_REMOVE_PROFILES
        | LOCK_AND_REMOVE_PASSCODE
        | ERASE_DEVICE
        | QUERY_DEVICE_INFO
        | QUERY_NETWORK_INFO
        | INSPECT_PROVISIONING_PROFILES
        | INSTALL_REMOVE_PROVISIONING_PROFILES
        | INSPECT_INSTALLED_APPS
        | QUERY_RESTRICTIONS
        | QUERY_SECURITY
        | CHANGE_SETTINGS
        | MANAGE_APPS;
    mdm.extend([
        ("ServerURL".into(), Value::from(server)),
        ("Topic".into(), topic.into()),
        ("IdentityCertificateUUID".into(), DEVICE.into()),
        ("SignMessage".into(), true.into()),
        ("CheckOutWhenRemoved".into(), true.into()),
        ("AccessRights".into(), access_rights.into()),
        // Apple's com.apple.mdm.yaml: per-user-connections "must be present
        // when managing Shared iPad or macOS devices" and cannot be added or
        // removed by a later update. The enrolling local user still gets a
        // user channel; NanoMDM declines UserAuthenticate (network users)
        // with HTTP 410 by default (service/nanomdm/ua.go), and sync only
        // ever queues commands on the device channel.
        (
            "ServerCapabilities".into(),
            Value::Array(vec!["com.apple.mdm.per-user-connections".into()]),
        ),
    ]);
    let mut profile = payload(
        "Configuration",
        "27D7AC6E-152F-4DA0-A26C-46F41D529326",
        "enrollment",
    );
    profile.insert("PayloadScope".into(), "System".into());
    profile.insert("PayloadDisplayName".into(), "Local Mac management".into());
    profile.insert(
        "PayloadContent".into(),
        Value::Array(vec![ca.into(), client.into(), mdm.into()]),
    );
    xml(profile.into())
}

// Replace the top-level PayloadUUID with one derived from the profile's
// bytes. macOS replaces a profile with the same PayloadIdentifier and lists
// the installed PayloadUUID, so the UUID identifies the installed policy.
pub fn versioned(bytes: &[u8]) -> Result<(String, Vec<u8>)> {
    let hex: String = digest(bytes)?[..16]
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let uuid = [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-");
    let mut profile = Value::from_reader_xml(bytes)?
        .into_dictionary()
        .ok_or("privacy profile is not a dictionary")?;
    profile.insert("PayloadUUID".into(), uuid.as_str().into());
    Ok((uuid, xml(profile.into())?))
}

pub fn install(uuid: &str, profile: Vec<u8>) -> Result<Vec<u8>> {
    let command = Dictionary::from_iter([
        ("RequestType", Value::from("InstallProfile")),
        ("Payload", Value::Data(profile)),
    ]);
    xml(Dictionary::from_iter([
        ("CommandUUID", Value::from(uuid)),
        ("Command", command.into()),
    ])
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enrollment_binds_identity_and_grants_every_management_right() {
        let url = "https://127.0.0.1:9443/mdm";
        let bytes = enrollment(url, "topic", vec![1], vec![2], "password").unwrap();
        let profile = Value::from_reader_xml(&bytes[..])
            .unwrap()
            .into_dictionary()
            .unwrap();
        assert_eq!(profile["PayloadScope"].as_string(), Some("System"));
        let payloads = profile["PayloadContent"].as_array().unwrap();
        assert_eq!(payloads.len(), 3);
        let by_type = |kind: &str| {
            payloads
                .iter()
                .filter_map(Value::as_dictionary)
                .find(|p| p["PayloadType"].as_string() == Some(kind))
                .unwrap()
        };
        assert_eq!(
            by_type("com.apple.security.root")["PayloadContent"].as_data(),
            Some(&[1][..])
        );
        let device = by_type("com.apple.security.pkcs12");
        let mdm = by_type("com.apple.mdm");
        assert_eq!(mdm["IdentityCertificateUUID"], device["PayloadUUID"]);
        assert_eq!(mdm["ServerURL"].as_string(), Some(url));
        // Every right Apple defines: the owner chose full rights on 2026-12-19.
        assert_eq!(mdm["AccessRights"].as_unsigned_integer(), Some(8191));
        assert_eq!(mdm["SignMessage"].as_boolean(), Some(true));
        assert_eq!(
            mdm["ServerCapabilities"].as_array().map(Vec::as_slice),
            Some(&["com.apple.mdm.per-user-connections".into()][..])
        );
        assert!(!mdm.contains_key("CheckInURL"));
    }

    #[test]
    fn installs_the_original_profile_as_data() {
        let profile = b"<?xml version=\"1.0\"?>\n<plist><dict/></plist>\n";
        let bytes = install("command", profile.to_vec()).unwrap();
        let plist = Value::from_reader_xml(&bytes[..])
            .unwrap()
            .into_dictionary()
            .unwrap();
        let command = plist["Command"].as_dictionary().unwrap();
        assert_eq!(command["RequestType"].as_string(), Some("InstallProfile"));
        assert_eq!(command["Payload"].as_data(), Some(&profile[..]));
    }

    #[test]
    fn versioned_uuid_identifies_the_policy_contents() {
        let profile = |service: &str| {
            xml(Dictionary::from_iter([
                ("PayloadIdentifier", Value::from("example.privacy")),
                ("PayloadUUID", "E402DB46-F717-43A9-A708-94608903FF89".into()),
                ("Service", service.into()),
            ])
            .into())
            .unwrap()
        };
        let (uuid, bytes) = versioned(&profile("Accessibility")).unwrap();
        let sent = Value::from_reader_xml(&bytes[..])
            .unwrap()
            .into_dictionary()
            .unwrap();
        assert!(crate::uuid_shaped(&uuid));
        assert_eq!(sent["PayloadUUID"].as_string(), Some(uuid.as_str()));
        assert_eq!(
            sent["PayloadIdentifier"].as_string(),
            Some("example.privacy")
        );
        assert_eq!(sent["Service"].as_string(), Some("Accessibility"));
        assert_eq!(versioned(&profile("Accessibility")).unwrap().0, uuid);
        assert_ne!(versioned(&profile("Calendar")).unwrap().0, uuid);
    }
}
