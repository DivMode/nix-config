use crate::{Result, digest, matches, openssl, profiles, publish, run, save, uuid_shaped};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

fn missing(path: &str) -> std::io::Result<bool> {
    Ok(!Path::new(path).try_exists()?)
}

fn key(path: &str, group: Option<&str>) -> Result<()> {
    if missing(path)? {
        let bytes = openssl(&["genrsa", "2048"])?;
        publish(
            path,
            &bytes,
            if group.is_some() { 0o440 } else { 0o600 },
            group,
        )?;
    }
    Ok(())
}

fn tls(group: &str) -> Result<()> {
    key("ca.key", None)?;
    if missing("ca.pem")? {
        let ca = openssl(&[
            "req",
            "-x509",
            "-key",
            "ca.key",
            "-days",
            "7300",
            "-subj",
            "/CN=Local MDM TLS CA",
            "-addext",
            "basicConstraints=critical,CA:TRUE,pathlen:0",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign",
            "-addext",
            "nameConstraints=critical,permitted;IP:127.0.0.1/255.255.255.255,permitted;DNS:localhost,excluded;DNS:.localhost",
        ])?;
        save("ca.pem", &ca)?;
    }
    key("server.key", Some(group))?;
    // Keep the same private key, so only the certificate changes on renewal.
    let renewing = !missing("server.pem")?;
    if !renewing
        || !Command::new("openssl")
            .args([
                "x509",
                "-in",
                "server.pem",
                "-checkend",
                "5184000",
                "-noout",
            ])
            .output()?
            .status
            .success()
    {
        let leaf = openssl(&[
            "req",
            "-x509",
            "-key",
            "server.key",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca.key",
            "-days",
            "825",
            "-subj",
            "/CN=localhost",
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-addext",
            "keyUsage=critical,digitalSignature,keyEncipherment",
            "-addext",
            "extendedKeyUsage=serverAuth",
            "-addext",
            "subjectAltName=IP:127.0.0.1,DNS:localhost",
        ])?;
        // Ghostunnel reads its certificate at start. Post-activation restarts
        // it once for a renewal; a first certificate precedes its first start.
        // Record the restart before replacing the certificate, so an
        // interrupted activation cannot leave the old one served.
        if renewing {
            save("server.renewed", b"")?;
        }
        publish("server.pem", &leaf, 0o440, Some(group))?;
    }
    Ok(())
}

fn identity(group: &str) -> Result<()> {
    key("device.key", None)?;
    if missing("device.pem")? {
        let device = openssl(&[
            "req",
            "-x509",
            "-key",
            "device.key",
            "-days",
            "7300",
            "-subj",
            "/CN=Local MDM device",
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-addext",
            "keyUsage=critical,digitalSignature",
            "-addext",
            "extendedKeyUsage=clientAuth",
        ])?;
        publish("device.pem", &device, 0o440, Some(group))?;
    }
    if missing("password")? {
        save("password", &openssl(&["rand", "-hex", "32"])?)?;
    }
    if missing("device.p12")? {
        // Security.framework's PKCS#12 import uses the traditional PBE format.
        let p12 = openssl(&[
            "pkcs12",
            "-export",
            "-inkey",
            "device.key",
            "-in",
            "device.pem",
            "-passout",
            "file:password",
            "-keypbe",
            "PBE-SHA1-3DES",
            "-certpbe",
            "PBE-SHA1-3DES",
            "-macalg",
            "sha1",
        ])?;
        save("device.p12", &p12)?;
    }
    for name in ["api-key", "webhook-key"] {
        if missing(name)? {
            publish(name, &openssl(&["rand", "-hex", "32"])?, 0o440, Some(group))?;
        }
    }
    Ok(())
}

fn csr(name: &str, subject: &str) -> Result<()> {
    let path = format!("{name}.csr");
    let private = format!("{name}.key");
    key(&private, None)?;
    if missing(&path)? {
        save(
            &path,
            &openssl(&["req", "-new", "-key", &private, "-subj", subject])?,
        )?;
    }
    Ok(())
}

// Apple Business's "Connect external device management" takes a public key
// certificate and encrypts the server token to it, renewals included, so the
// key is made once and kept. It does not depend on the MDM CSR certificate.
// NanoDEP reads only PKCS#1 keys (cryptoutil/pem.go), and OpenSSL 3 writes
// PKCS#8 unless told otherwise.
fn ade_key(public: &str) -> Result<()> {
    if missing("dep.key")? {
        save("dep.key", &openssl(&["genrsa", "-traditional", "2048"])?)?;
    }
    if missing("dep.pem")? {
        save(
            "dep.pem",
            &openssl(&[
                "req", "-new", "-x509", "-key", "dep.key", "-days", "3650", "-subj",
                "/CN=nix-config ADE",
            ])?,
        )?;
    }
    publish(&format!("{public}/dep.pem"), &fs::read("dep.pem")?, 0o644, None)
}

// Darwin sys/fcntl.h. O_NOFOLLOW_ANY covers every component, including the
// owner-controlled parent directories. Nonblocking open also handles FIFOs.
fn inbox_cert(inbox: &str, name: &str, key: &str) -> Result<Option<Vec<u8>>> {
    const O_NOFOLLOW_ANY: i32 = 0x20000000;
    const O_NONBLOCK: i32 = 0x4;
    let path = Path::new(inbox).join(name);
    let file = match File::options()
        .read(true)
        .custom_flags(O_NOFOLLOW_ANY | O_NONBLOCK)
        .open(path)
    {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if !file.metadata()?.is_file() {
        return Err(format!("{name} must be a regular file").into());
    }
    let mut data = Vec::new();
    file.take(65537).read_to_end(&mut data)?;
    if data.len() > 65536 {
        return Err(format!("{name} is too large").into());
    }
    // Normalize exactly one certificate. Never pass an appended PEM key or
    // unrelated contents from the inbox through to NanoMDM or mdmutil.
    let pem = run("openssl", &["x509", "-outform", "PEM"], &data)?;
    let public = run("openssl", &["x509", "-noout", "-pubkey"], &pem)?;
    if public != openssl(&["pkey", "-in", key, "-pubout"])? {
        return Err(format!("{name} does not match {key}").into());
    }
    Ok(Some(pem))
}

pub fn topic(pem: &[u8]) -> Result<String> {
    let subject = String::from_utf8(run(
        "openssl",
        &[
            "x509",
            "-noout",
            "-subject",
            "-nameopt",
            "sep_multiline,sname,esc_ctrl,esc_msb",
        ],
        pem,
    )?)?;
    let topic = subject
        .lines()
        .find_map(|line| line.trim().strip_prefix("UID="))
        .ok_or("missing APNs certificate UID")?;
    let uuid = topic
        .strip_prefix("com.apple.mgmt.External.")
        .ok_or("unexpected APNs topic")?;
    if !uuid_shaped(uuid) {
        return Err("invalid APNs topic UUID".into());
    }
    Ok(topic.to_owned())
}

fn push_request(public: &str, intermediate: &str, root: &str) -> Result<()> {
    csr("push", "/CN=nix-config MDM push")?;
    let output = format!("{public}/PushCertificateRequest.b64");
    let mut inputs = Vec::new();
    for path in ["mdm.pem", "push.csr", intermediate, root] {
        inputs.extend(digest(&fs::read(path)?)?);
    }
    if missing(&output)? || !matches("request.inputs", &inputs)? {
        let signed = run(
            "mdmutil",
            &[
                "mdmcsr-sign",
                "-apns-csr",
                "push.csr",
                "-mdmcsr-private-key",
                "mdmcsr.key",
                "-mdmcsr-certificate",
                "mdm.pem",
                "-intermediate",
                intermediate,
                "-root-ca",
                root,
                "-out",
                "-",
            ],
            &[],
        )?;
        publish(&output, &signed, 0o644, None)?;
        save("request.inputs", &inputs)?;
    }
    Ok(())
}

// Apple issues the MDM vendor and push certificates for a year, and only
// the owner's Apple sign-in renews them. `None` while more than 30 days
// remain, else the certificate's notAfter date.
fn expiring(pem: &str) -> Result<Option<String>> {
    let fresh = Command::new("openssl")
        .args(["x509", "-in", pem, "-checkend", "2592000", "-noout"])
        .output()?;
    if fresh.status.success() {
        return Ok(None);
    }
    let end = String::from_utf8(openssl(&["x509", "-in", pem, "-noout", "-enddate"])?)?;
    let date = end.trim().strip_prefix("notAfter=").ok_or("missing notAfter")?;
    Ok(Some(date.to_owned()))
}

// Activation prints this, so the owner sees it on every rebuild in the last
// 30 days. A failed check is reported, never fatal.
fn warn_expiry(pem: &str, what: &str, renewal: &str) {
    match expiring(pem) {
        Ok(None) => {}
        Ok(Some(date)) => eprintln!("warning: the {what} expires {date}. {renewal}"),
        Err(e) => eprintln!("warning: could not read the {what} expiry: {e}"),
    }
}

pub fn prepare(args: &[String]) -> Result<()> {
    let [public, inbox, user, group, server, intermediate, root] = args else {
        return Err(
            "expected public directory, inbox, login user, service group, server URL and Apple chain"
                .into(),
        );
    };
    let group = &format!(":{group}");
    tls(group)?;
    identity(group)?;
    csr("mdmcsr", "/CN=nix-config MDM CSR")?;
    publish(
        &format!("{public}/mdmcsr.csr"),
        &fs::read("mdmcsr.csr")?,
        0o644,
        None,
    )?;

    ade_key(public)?;

    if let Some(cert) = inbox_cert(inbox, "mdm.cer", "mdmcsr.key")? {
        save("mdm.pem", &cert)?;
    }
    if missing("mdm.pem")? {
        return Ok(());
    }
    warn_expiry(
        "mdm.pem",
        "MDM vendor certificate",
        &format!(
            "In the Apple Developer portal, create a new MDM CSR certificate from {public}/mdmcsr.csr, save it as {inbox}/mdm.cer and rebuild."
        ),
    );
    push_request(public, intermediate, root)?;
    if let Some(cert) = inbox_cert(inbox, "push.pem", "push.key")? {
        topic(&cert)?;
        save("push.pem", &cert)?;
    }
    if missing("push.pem")? {
        return Ok(());
    }
    warn_expiry(
        "push.pem",
        "MDM push certificate",
        &format!(
            "Renew it (not Create) at https://identity.apple.com/pushcert with the same Apple Account, uploading {public}/PushCertificateRequest.b64, save the download as {inbox}/push.pem and rebuild."
        ),
    );
    let profile = profiles::enrollment(
        server,
        &topic(&fs::read("push.pem")?)?,
        openssl(&["x509", "-in", "ca.pem", "-outform", "DER"])?,
        fs::read("device.p12")?,
        fs::read_to_string("password")?.trim(),
    )?;
    // It carries the device identity and its password. Only the login user
    // who approves enrollment may read it.
    publish(
        &format!("{public}/enroll.mobileconfig"),
        &profile,
        0o400,
        Some(user),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::expiring;
    use crate::openssl;
    use std::fs;

    fn certificate(dir: &std::path::Path, days: &str) -> String {
        let path = dir.join(format!("{days}.pem"));
        let key = dir.join("key.pem");
        let (path, key) = (path.to_str().unwrap(), key.to_str().unwrap());
        openssl(&[
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", key, "-out", path,
            "-days", days, "-subj", "/CN=expiry test",
        ])
        .unwrap();
        path.to_owned()
    }

    #[test]
    fn warns_only_in_the_last_thirty_days() {
        let dir = std::env::temp_dir().join(format!("nix-mdm-expiry-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let soon = expiring(&certificate(&dir, "29")).unwrap();
        assert!(soon.is_some_and(|date| date.ends_with("GMT")));
        assert_eq!(expiring(&certificate(&dir, "31")).unwrap(), None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
