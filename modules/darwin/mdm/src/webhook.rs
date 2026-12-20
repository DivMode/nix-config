use crate::{Result, run, sync};
use serde_json::Value;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::fd::AsFd;
use std::time::Duration;

fn request(input: impl Read) -> Result<(String, Vec<u8>)> {
    let mut reader = BufReader::new(input);
    let mut headers = (&mut reader).take(8192);
    let mut line = String::new();
    headers.read_line(&mut line)?;
    if line != "POST / HTTP/1.1\r\n" {
        return Err("expected webhook POST".into());
    }
    let mut length = None;
    let mut signature = None;
    loop {
        line.clear();
        headers.read_line(&mut line)?;
        if line == "\r\n" {
            break;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or("invalid or oversized webhook headers")?;
        if key.eq_ignore_ascii_case("Content-Length") {
            if length.replace(value.trim().parse::<usize>()?).is_some() {
                return Err("duplicate Content-Length".into());
            }
        } else if key.eq_ignore_ascii_case("Transfer-Encoding") {
            return Err("unsupported Transfer-Encoding".into());
        } else if key.eq_ignore_ascii_case("X-Hmac-Signature") {
            signature = Some(value.trim().to_owned());
        }
    }
    let signature = signature.ok_or("missing webhook signature")?;
    let length = length
        .filter(|&n| n <= 1024 * 1024)
        .ok_or("invalid webhook size")?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok((signature, body))
}

// NanoMDM service/webhook signs the raw body. Use macOS CommonCrypto so
// the shared secret never needs to appear in an OpenSSL command line.
fn authenticated(signature: &str, body: &[u8], key: &[u8]) -> Result<bool> {
    unsafe extern "C" {
        fn CCHmac(
            alg: u32,
            key: *const u8,
            keylen: usize,
            data: *const u8,
            len: usize,
            out: *mut u8,
        );
        fn timingsafe_bcmp(a: *const u8, b: *const u8, len: usize) -> i32;
    }
    const SHA256: u32 = 2;
    let mut tag = [0u8; 32];
    // SAFETY: slices live through the call, SHA-256 writes exactly 32 bytes.
    unsafe {
        CCHmac(
            SHA256,
            key.as_ptr(),
            key.len(),
            body.as_ptr(),
            body.len(),
            tag.as_mut_ptr(),
        )
    };
    let expected = run("openssl", &["base64", "-A"], &tag)?;
    // SAFETY: both buffers have exactly the checked length.
    Ok(signature.len() == expected.len()
        && unsafe { timingsafe_bcmp(signature.as_ptr(), expected.as_ptr(), expected.len()) == 0 })
}

fn event(input: impl Read) -> Result<Value> {
    let (signature, body) = request(input)?;
    if !authenticated(
        &signature,
        &body,
        fs::read_to_string("webhook-key")?.trim().as_bytes(),
    )? {
        return Err("invalid webhook signature".into());
    }
    Ok(serde_json::from_slice(&body)?)
}

pub fn serve(args: &[String]) -> Result<()> {
    let mut socket = TcpStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    let result = event(&socket);
    let status = if result.is_ok() {
        "200 OK"
    } else {
        "400 Bad Request"
    };
    write!(
        socket,
        "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )?;
    let event = result?;
    match event["topic"].as_str() {
        Some("mdm.TokenUpdate") => sync::sync(args, Some(&event["checkin_event"]))?,
        Some("mdm.CheckOut") => sync::checkout(&event["checkin_event"])?,
        Some("mdm.Connect") => {
            let report = &event["acknowledge_event"];
            if report["status"] == "Error" {
                eprintln!(
                    "nix-mdm: Error reported for command {}",
                    report["command_uuid"]
                );
            }
            sync::report(args, report)?;
        }
        _ => (),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_one_bounded_request_without_waiting_for_eof() {
        let prefix = "POST / HTTP/1.1\r\nX-Hmac-Signature: tag\r\nContent-Length: ";
        let parse = |tail: &str| request(format!("{prefix}{tail}").as_bytes());
        assert_eq!(
            parse("2\r\n\r\n{}next").unwrap(),
            ("tag".into(), b"{}".to_vec())
        );
        assert!(parse("3\r\n\r\n{}").is_err());
        assert!(parse(&format!("1048577\r\n\r\n{}", "x".repeat(1048577))).is_err());
        assert!(parse("2\r\nContent-Length: 3\r\n\r\n{}x").is_err());
        assert!(parse(&format!("2\r\nX: {}\r\n\r\n{{}}", "x".repeat(8192))).is_err());
    }
}
