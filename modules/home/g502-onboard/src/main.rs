//! Read, set, and lock the DPI of a Logitech G502 X LIGHTSPEED onboard profile.
//! The mouse runs from onboard memory. G HUB was removed, so this replaces it
//! for DPI changes. `set-dpi` writes the value into ALL five DPI levels: on
//! power-on the firmware did not start at the level that profile byte 1
//! (default index) names (index 4 = 3200 still woke at 1200), while an
//! all-3200 table woke at 3200 (observed 2026-12-01). See
//! `docs/research/2026-12-01-g502-lightspeed-receiver-empty-reports.md`.

use hidapi::{HidApi, HidDevice};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

const DEVICE_INDEX: u8 = 0x01;
const SOFTWARE_ID: u8 = 0x0a;
const REPORT_PAYLOAD_SIZE: usize = 16;
const DEFAULT_DPI_INDEX_BYTE: usize = 1;
const PROFILE_BUTTONS_OFFSET: usize = 32;
const BINDING_SIZE: usize = 4;
const DIRECTORY_SECTOR: u16 = 0x0000;

enum Command {
    Status,
    SetDpi(u16),
    Lock,
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = match (args.next().as_deref(), args.next(), args.next()) {
        (Some("status"), None, None) => Some(Command::Status),
        (Some("set-dpi"), Some(dpi), None) => dpi.parse().ok().map(Command::SetDpi),
        (Some("lock"), None, None) => Some(Command::Lock),
        _ => None,
    };
    let Some(command) = command else {
        eprintln!("Usage: g502-onboard status | g502-onboard set-dpi <DPI> | g502-onboard lock");
        return ExitCode::from(2);
    };

    match run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("g502-onboard: {error}");
            ExitCode::FAILURE
        }
    }
}

struct Receiver {
    short: HidDevice,
    long: HidDevice,
}

impl Receiver {
    fn open() -> Result<Self, String> {
        let api = HidApi::new().map_err(|error| format!("could not initialize HID: {error}"))?;
        let open_interface = |usage| {
            let mut interfaces = api.device_list().filter(|device| {
                device.vendor_id() == 0x046d
                    && device.product_id() == 0xc547
                    && device.usage_page() == 0xff00
                    && device.usage() == usage
            });
            let interface = interfaces.next().ok_or_else(|| {
                format!("G502 X LIGHTSPEED receiver interface 0x{usage:04x} not found")
            })?;
            if interfaces.next().is_some() {
                return Err(format!(
                    "multiple G502 X LIGHTSPEED receiver interfaces with usage 0x{usage:04x}"
                ));
            }
            interface.open_device(&api).map_err(|error| {
                format!("could not open receiver interface 0x{usage:04x}: {error}")
            })
        };
        let short = open_interface(0x0001)?;
        let long = open_interface(0x0002)?;
        long.set_blocking_mode(false)
            .map_err(|error| format!("could not configure receiver reads: {error}"))?;
        Ok(Self { short, long })
    }

    fn call(
        &self,
        feature: u8,
        function: u8,
        params: &[u8],
        operation: &str,
    ) -> Result<[u8; REPORT_PAYLOAD_SIZE], String> {
        let function_and_id = (function << 4) | SOFTWARE_ID;
        let mut request = [0; 4 + REPORT_PAYLOAD_SIZE];
        request[..4].copy_from_slice(&[0x11, DEVICE_INDEX, feature, function_and_id]);
        request[4..4 + params.len()].copy_from_slice(params);
        let (device, report) = if params.len() <= 3 {
            request[0] = 0x10;
            (&self.short, &request[..7])
        } else {
            (&self.long, &request[..])
        };
        let written = device
            .write(report)
            .map_err(|error| format!("{operation}: could not send HID report: {error}"))?;
        if written != report.len() {
            return Err(format!("{operation}: incomplete HID report write"));
        }

        let start = Instant::now();
        let mut reply = [0; 64];
        let mut receiver_unknown_device = false;
        while start.elapsed() < Duration::from_secs(2) {
            // Replies arrive on both handles. Reading both lets a duplicate
            // from this request get mistaken for the next request's reply.
            let length = self
                .long
                .read(&mut reply)
                .map_err(|error| format!("{operation}: could not read receiver reply: {error}"))?;
            if length >= 6 && reply[1] == DEVICE_INDEX {
                if matches!(reply[2], 0x8f | 0xff)
                    && reply[3] == feature
                    && reply[4] == function_and_id
                {
                    // Receiver (HID++ 1.0, 0x8f) error 0x08 = unknown device.
                    // This receiver can send it provisionally before the real
                    // reply (seen on macOS by the Squeak project), so keep
                    // waiting and only report it if no reply follows.
                    if reply[2] == 0x8f && reply[5] == 0x08 {
                        receiver_unknown_device = true;
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    // Device (HID++ 2.0, 0xff) error 0x08 = busy.
                    if reply[2] == 0xff && reply[5] == 0x08 {
                        return Err(format!("{operation}: the mouse is busy; retry"));
                    }
                    return Err(format!("{operation}: HID++ error 0x{:02x}", reply[5]));
                }
                if reply[..4] == [0x11, DEVICE_INDEX, feature, function_and_id] {
                    if length < request.len() {
                        return Err(format!("{operation}: incomplete HID++ long reply"));
                    }
                    let mut payload = [0; REPORT_PAYLOAD_SIZE];
                    payload.copy_from_slice(&reply[4..request.len()]);
                    return Ok(payload);
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
        if receiver_unknown_device {
            return Err(format!(
                "{operation}: the mouse is not connected (off or asleep); move it and retry"
            ));
        }
        Err(format!(
            "{operation}: mouse is not answering (it may be off or asleep)"
        ))
    }

    fn read_sector(&self, feature: u8, sector: u16, size: u16) -> Result<Vec<u8>, String> {
        let [sector_hi, sector_lo] = sector.to_be_bytes();
        let mut data = vec![0; usize::from(size)];
        for offset in (0..size).step_by(REPORT_PAYLOAD_SIZE) {
            // The final read must end at the sector boundary, even if it overlaps.
            let offset = offset.min(size - REPORT_PAYLOAD_SIZE as u16);
            let [offset_hi, offset_lo] = offset.to_be_bytes();
            let chunk = self.call(
                feature,
                5,
                &[sector_hi, sector_lo, offset_hi, offset_lo],
                "memoryRead",
            )?;
            let start = usize::from(offset);
            data[start..start + REPORT_PAYLOAD_SIZE].copy_from_slice(&chunk);
        }
        Ok(data)
    }

    fn write_sector(&self, feature: u8, sector: u16, data: &[u8]) -> Result<(), String> {
        let [sector_hi, sector_lo] = sector.to_be_bytes();
        let size = u16::try_from(data.len()).expect("validated sector size");
        let [size_hi, size_lo] = size.to_be_bytes();
        self.call(
            feature,
            6,
            &[sector_hi, sector_lo, 0, 0, size_hi, size_lo],
            "memoryAddrWrite",
        )?;
        for chunk in data.chunks(REPORT_PAYLOAD_SIZE) {
            let mut params = [0; REPORT_PAYLOAD_SIZE];
            params[..chunk.len()].copy_from_slice(chunk);
            self.call(feature, 7, &params, "memoryWrite")?;
        }
        self.call(feature, 8, &[], "memoryWriteEnd")?;
        if self.read_sector(feature, sector, size)? != data {
            return Err(format!(
                "sector 0x{sector:04x} read-back differs from the written data"
            ));
        }
        Ok(())
    }

    fn lock_profile(
        &self,
        feature: u8,
        sector: u16,
        size: u16,
        profile: &[u8],
        button_count: u8,
    ) -> Result<(), String> {
        let directory = self.read_sector(feature, DIRECTORY_SECTOR, size)?;
        // Validate both sectors and finish both edits before writing either one.
        let plan = LockPlan::new(sector, profile, &directory, button_count)?;
        if !plan.bindings.is_empty() {
            self.write_sector(feature, sector, &plan.profile)?;
        }
        if !plan.entries.is_empty() {
            self.write_sector(feature, DIRECTORY_SECTOR, &plan.directory)?;
        }

        // Reload even after a no-op so a prior run that saved both sectors
        // but failed to reload can be retried.
        self.call(feature, 3, &sector.to_be_bytes(), "setCurrentProfile")
            .map_err(|error| format!("could not reload profile 0x{sector:04x}: {error}"))?;
        // Output only after every write and the reload: a failed stdout write
        // panics, and must not interrupt the sequence halfway.
        if plan.bindings.is_empty() && plan.entries.is_empty() {
            println!("Nothing needed changing.");
        } else {
            print_list(
                "Disabled bindings",
                plan.bindings.iter().map(LockBinding::description),
            );
            print_list(
                "Disabled directory entries",
                plan.entries.iter().map(DirectoryEntry::description),
            );
            // Reselecting the active profile did not change the running DPI on
            // this mouse (observed 2026-12-01), so do not claim the change is live.
            println!(
                "Saved to profile 0x{sector:04x}. Switch the mouse off and on before testing the buttons."
            );
        }
        Ok(())
    }
}

struct Profile {
    report_rate: u8,
    default_index: u8,
    dpis: [u16; 5],
}

impl Profile {
    fn parse(data: &[u8]) -> Self {
        // Format 3 stores the DPI shift index in byte 2, followed by the DPI table.
        Self {
            report_rate: data[0],
            default_index: data[DEFAULT_DPI_INDEX_BYTE],
            dpis: std::array::from_fn(|index| {
                let offset = 3 + 2 * index;
                u16::from_le_bytes([data[offset], data[offset + 1]])
            }),
        }
    }
}

struct LockBinding {
    index: usize,
    action: &'static str,
}

impl LockBinding {
    fn offset(&self) -> usize {
        PROFILE_BUTTONS_OFFSET + BINDING_SIZE * self.index
    }

    fn description(&self) -> String {
        format!("button {} ({})", self.index + 1, self.action)
    }
}

fn lockable_bindings(profile: &[u8], button_count: u8) -> Result<Vec<LockBinding>, String> {
    let end = PROFILE_BUTTONS_OFFSET + BINDING_SIZE * usize::from(button_count);
    let bindings = profile[..profile.len() - 2]
        .get(PROFILE_BUTTONS_OFFSET..end)
        .ok_or_else(|| {
            format!("{button_count} button bindings do not fit in the profile sector")
        })?;
    Ok(bindings
        .chunks_exact(BINDING_SIZE)
        .enumerate()
        .filter_map(|(index, binding)| {
            let action = match (binding[0], binding[1]) {
                (0x90, 0x03) => "next DPI",
                (0x90, 0x04) => "previous DPI",
                (0x90, 0x05) => "cycle DPI",
                (0x90, 0x06) => "default DPI",
                (0x90, 0x07) => "DPI shift",
                (0x90, 0x08) => "next profile",
                (0x90, 0x09) => "previous profile",
                (0x90, 0x0a) => "cycle profile",
                _ => return None,
            };
            Some(LockBinding { index, action })
        })
        .collect())
}

struct DirectoryEntry {
    sector: u16,
    enabled: bool,
    flag_offset: usize,
}

impl DirectoryEntry {
    fn description(&self) -> String {
        format!("0x{:04x}", self.sector)
    }
}

fn directory_entries(directory: &[u8]) -> Result<Vec<DirectoryEntry>, String> {
    let mut entries = Vec::new();
    for (index, bytes) in directory[..directory.len() - 2].chunks_exact(4).enumerate() {
        let sector = u16::from_be_bytes([bytes[0], bytes[1]]);
        if sector == 0xffff {
            return Ok(entries);
        }
        entries.push(DirectoryEntry {
            sector,
            enabled: bytes[2] != 0,
            flag_offset: 4 * index + 2,
        });
    }
    Err("profile directory has no terminator (0xffff)".into())
}

struct LockPlan {
    profile: Vec<u8>,
    directory: Vec<u8>,
    bindings: Vec<LockBinding>,
    entries: Vec<DirectoryEntry>,
}

impl LockPlan {
    fn new(
        sector: u16,
        profile: &[u8],
        directory: &[u8],
        button_count: u8,
    ) -> Result<Self, String> {
        if sector == DIRECTORY_SECTOR {
            return Err("the current profile points to the directory sector (0x0000)".into());
        }
        verify_sector_crc("profile", profile)?;
        verify_sector_crc("profile directory", directory)?;
        let bindings = lockable_bindings(profile, button_count)?;
        let entries = directory_entries(directory)?;
        if !entries
            .iter()
            .any(|entry| entry.sector == sector && entry.enabled)
        {
            return Err(format!(
                "current profile 0x{sector:04x} has no enabled directory entry"
            ));
        }
        let entries: Vec<_> = entries
            .into_iter()
            .filter(|entry| entry.sector != sector && entry.enabled)
            .collect();

        let mut updated_profile = profile.to_vec();
        for binding in &bindings {
            let offset = binding.offset();
            updated_profile[offset..offset + BINDING_SIZE].fill(0xff);
        }
        let profile = finish_sector_edit(profile, updated_profile, |offset| {
            bindings.iter().any(|binding| {
                (binding.offset()..binding.offset() + BINDING_SIZE).contains(&offset)
            })
        });
        let mut updated_directory = directory.to_vec();
        for entry in &entries {
            updated_directory[entry.flag_offset] = 0;
        }
        let directory = finish_sector_edit(directory, updated_directory, |offset| {
            entries.iter().any(|entry| entry.flag_offset == offset)
        });
        Ok(Self {
            profile,
            directory,
            bindings,
            entries,
        })
    }
}

fn print_list(label: &str, items: impl Iterator<Item = String>) {
    let items: Vec<_> = items.collect();
    if items.is_empty() {
        println!("{label}: none");
    } else {
        println!("{label}: {}", items.join(", "));
    }
}

fn sector_crc(data: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for &byte in &data[..data.len() - 2] {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn stored_crc(data: &[u8]) -> u16 {
    let end = data.len();
    u16::from_be_bytes([data[end - 2], data[end - 1]])
}

fn verify_sector_crc(label: &str, data: &[u8]) -> Result<(), String> {
    let stored = stored_crc(data);
    let computed = sector_crc(data);
    if stored != computed {
        return Err(format!(
            "{label} CRC does not verify (stored 0x{stored:04x}, computed 0x{computed:04x})"
        ));
    }
    Ok(())
}

#[cfg(test)]
fn update_default_index(original: &[u8], index: u8) -> Vec<u8> {
    let mut updated = original.to_vec();
    updated[DEFAULT_DPI_INDEX_BYTE] = index;
    finish_sector_edit(original, updated, |offset| offset == DEFAULT_DPI_INDEX_BYTE)
}

const DPI_TABLE: std::ops::Range<usize> = 3..13;

/// Every DPI level set to `dpi` (five little-endian u16 values at bytes 3..13).
fn set_dpi_table(original: &[u8], dpi: u16) -> Vec<u8> {
    let mut updated = original.to_vec();
    for level in updated[DPI_TABLE].chunks_exact_mut(2) {
        level.copy_from_slice(&dpi.to_le_bytes());
    }
    finish_sector_edit(original, updated, |offset| DPI_TABLE.contains(&offset))
}

fn finish_sector_edit(
    original: &[u8],
    mut updated: Vec<u8>,
    can_change: impl Fn(usize) -> bool,
) -> Vec<u8> {
    assert_eq!(original.len(), updated.len());
    let crc = sector_crc(&updated);
    let crc_offset = updated.len() - 2;
    updated[crc_offset..].copy_from_slice(&crc.to_be_bytes());
    assert!(
        original
            .iter()
            .zip(&updated)
            .enumerate()
            .all(|(offset, (before, after))| before == after
                || can_change(offset)
                || offset >= crc_offset),
        "unexpected changes outside the planned bytes and CRC"
    );
    updated
}

fn run(command: Command) -> Result<(), String> {
    let receiver = Receiver::open()?;
    let feature = receiver.call(0, 0, &[0x81, 0x00], "get OnboardProfiles feature")?[0];
    if feature == 0 {
        return Err("mouse does not support OnboardProfiles (0x8100)".into());
    }

    let info = receiver.call(feature, 0, &[], "getInfo")?;
    // Payload starts at report byte 4, so report bytes 11..13 are at 7..9.
    let size = u16::from_be_bytes([info[7], info[8]]);
    if !(32..=4096).contains(&size) {
        return Err(format!("implausible profile sector size {size}"));
    }
    let mode = receiver.call(feature, 2, &[], "getOnboardMode")?[0];
    let mode_name = match mode {
        1 => "onboard",
        2 => "host",
        _ => "unknown",
    };
    if !matches!(command, Command::Status) && mode != 1 {
        return Err(format!(
            "mouse is not in onboard mode (mode {mode}: {mode_name})"
        ));
    }

    let current = receiver.call(feature, 4, &[], "getCurrentProfile")?;
    let sector = u16::from_be_bytes([current[0], current[1]]);
    let data = receiver.read_sector(feature, sector, size)?;
    let button_count = info[5]; // getInfo report byte 9
    if matches!(command, Command::Lock) {
        return receiver.lock_profile(feature, sector, size, &data, button_count);
    }

    let profile = Profile::parse(&data);
    let default_dpi = profile.dpis.get(usize::from(profile.default_index));
    let stored = stored_crc(&data);
    let computed = sector_crc(&data);
    let verifies = stored == computed;

    let Command::SetDpi(dpi) = command else {
        println!("Onboard mode: {mode} ({mode_name})");
        println!("Current profile sector: 0x{sector:04x}");
        println!("Report rate byte: 0x{:02x}", profile.report_rate);
        println!("DPI table: {:?}", profile.dpis);
        let value = default_dpi.map_or_else(|| "unavailable".into(), |dpi| format!("{dpi} DPI"));
        println!("Default DPI index: {} ({value})", profile.default_index);
        let result = if verifies {
            "verified"
        } else {
            "does not verify"
        };
        println!("CRC: {result} (stored 0x{stored:04x}, computed 0x{computed:04x})");
        // The running DPI, read without writing: after a power cycle this is
        // what shows whether the stored levels took effect.
        let dpi_feature = receiver.call(0, 0, &[0x22, 0x01], "get AdjustableDPI feature")?[0];
        if dpi_feature != 0 {
            let live = receiver.call(dpi_feature, 2, &[0], "getSensorDpi")?;
            println!("Live DPI: {}", u16::from_be_bytes([live[1], live[2]]));
        }
        let directory = receiver.read_sector(feature, DIRECTORY_SECTOR, size)?;
        print_list(
            "Enabled directory entries",
            directory_entries(&directory)?
                .iter()
                .filter(|entry| entry.enabled)
                .map(DirectoryEntry::description),
        );
        print_list(
            "Bindings lock would disable",
            lockable_bindings(&data, button_count)?
                .iter()
                .map(LockBinding::description),
        );
        return Ok(());
    };

    if !verifies {
        return Err(format!(
            "profile CRC does not verify (stored 0x{stored:04x}, computed 0x{computed:04x})"
        ));
    }
    // The G502 X sensor (HERO 25K) runs 100-25600 DPI in 50-DPI steps.
    if !(100..=25_600).contains(&dpi) || dpi % 50 != 0 {
        return Err(format!(
            "{dpi} DPI is not supported: use 100-25600 in steps of 50"
        ));
    }
    let previous = profile.dpis;
    if previous.iter().any(|&level| level != dpi) {
        let updated = set_dpi_table(&data, dpi);
        receiver.write_sector(feature, sector, &updated)?;
        receiver
            .call(feature, 3, &sector.to_be_bytes(), "setCurrentProfile")
            .map_err(|error| {
                format!("profile was written and verified, but reload failed: {error}")
            })?;
    }
    // A profile reload does not change the running DPI (observed 2026-12-01),
    // so apply it live with AdjustableDPI (0x2201) and confirm what the sensor
    // now reports. The stored levels take effect at the next power-on.
    let dpi_feature = receiver.call(0, 0, &[0x22, 0x01], "get AdjustableDPI feature")?[0];
    if dpi_feature == 0 {
        return Err("mouse does not support AdjustableDPI (0x2201)".into());
    }
    let [hi, lo] = dpi.to_be_bytes();
    receiver.call(dpi_feature, 3, &[0, hi, lo], "setSensorDpi")?;
    let live = receiver.call(dpi_feature, 2, &[0], "getSensorDpi")?;
    let live = u16::from_be_bytes([live[1], live[2]]);
    if live != dpi {
        return Err(format!(
            "stored levels are {dpi}, but the sensor reports {live} DPI"
        ));
    }
    if previous.iter().all(|&level| level == dpi) {
        println!("Every DPI level was already {dpi}; live DPI confirmed {live}.");
    } else {
        println!(
            "Profile 0x{sector:04x}: DPI levels changed from {previous:?} to {dpi} at every level; live DPI confirmed {live}."
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Original 255-byte profile from sector 0x0001 on the G502 X LIGHTSPEED.
    const ORIGINAL: [u8; 255] = [
        0x01, 0x02, 0x00, 0x20, 0x03, 0xb0, 0x04, 0x40, 0x06, 0x60, 0x09, 0x80, 0x0c, 0xff, 0xff,
        0xff, 0xff, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x3c, 0x00,
        0x2c, 0x01, 0x80, 0x01, 0x00, 0x01, 0x80, 0x01, 0x00, 0x02, 0x80, 0x01, 0x00, 0x04, 0x80,
        0x01, 0x00, 0x08, 0x90, 0x07, 0x00, 0x00, 0x80, 0x01, 0x00, 0x10, 0x90, 0x01, 0x00, 0x00,
        0x90, 0x02, 0x00, 0x00, 0x90, 0x0a, 0x00, 0x00, 0x90, 0x03, 0x00, 0x00, 0x90, 0x04, 0x00,
        0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x0f, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x64, 0x00, 0x00, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x64, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x64, 0x00,
        0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x64, 0x00, 0x00, 0x00, 0xa4, 0x98,
    ];

    const DIRECTORY: [u8; 255] = {
        let mut data = [0xff; 255];
        let entries = [
            0x00, 0x01, 0x01, 0xff, 0x00, 0x02, 0x01, 0xff, 0x00, 0x03, 0x00, 0xff, 0x00, 0x04,
            0x00, 0xff, 0x00, 0x05, 0x00, 0xff,
        ];
        let mut offset = 0;
        while offset < entries.len() {
            data[offset] = entries[offset];
            offset += 1;
        }
        data[253] = 0x82;
        data[254] = 0x32;
        data
    };

    #[test]
    fn verifies_original_and_updated_crc() {
        assert_eq!(stored_crc(&ORIGINAL), 0xa498);
        assert_eq!(sector_crc(&ORIGINAL), 0xa498);

        let updated = update_default_index(&ORIGINAL, 0x04);
        assert_eq!(updated[1], 0x04);
        assert_eq!(stored_crc(&updated), 0x3fde);
        assert_eq!(sector_crc(&updated), 0x3fde);
    }

    #[test]
    fn parses_original_dpi_settings() {
        let profile = Profile::parse(&ORIGINAL);
        assert_eq!(profile.dpis, [800, 1200, 1600, 2400, 3200]);
        assert_eq!(profile.default_index, 2);
    }

    #[test]
    fn locks_profile_bindings_and_preserves_tilt() {
        let profile = update_default_index(&ORIGINAL, 0x04);
        let plan = LockPlan::new(0x0001, &profile, &DIRECTORY, 11).unwrap();
        for offset in [48, 64, 68, 72] {
            assert_eq!(&plan.profile[offset..offset + 4], &[0xff; 4]);
        }
        assert_eq!(&plan.profile[56..64], &profile[56..64]);
        assert_eq!(stored_crc(&plan.profile), 0x309f);
        assert_eq!(sector_crc(&plan.profile), 0x309f);
    }

    // The state the mouse accepted and woke into at 3200 after a power cycle:
    // locked bindings, factory default index 2, every DPI level 3200.
    #[test]
    fn sets_every_dpi_level_to_the_device_verified_state() {
        let locked = LockPlan::new(
            0x0001,
            &update_default_index(&ORIGINAL, 0x04),
            &DIRECTORY,
            11,
        )
        .unwrap()
        .profile;
        let updated = set_dpi_table(&update_default_index(&locked, 0x02), 3200);
        assert_eq!(Profile::parse(&updated).dpis, [3200; 5]);
        assert_eq!(&updated[..3], &[0x01, 0x02, 0x00]);
        assert_eq!(
            &updated[13..],
            &locked[13..253]
                .iter()
                .chain(&updated[253..])
                .copied()
                .collect::<Vec<_>>()[..]
        );
        assert_eq!(stored_crc(&updated), 0x2aea);
        assert_eq!(sector_crc(&updated), 0x2aea);
    }

    #[test]
    fn locks_directory_and_is_idempotent() {
        assert_eq!(stored_crc(&DIRECTORY), 0x8232);
        assert_eq!(sector_crc(&DIRECTORY), 0x8232);
        let profile = update_default_index(&ORIGINAL, 0x04);
        let plan = LockPlan::new(0x0001, &profile, &DIRECTORY, 11).unwrap();
        assert_eq!(plan.directory[6], 0x00);
        assert_eq!(plan.directory[..6], DIRECTORY[..6]);
        assert_eq!(plan.directory[7..253], DIRECTORY[7..253]);
        assert_eq!(stored_crc(&plan.directory), 0x4037);
        assert_eq!(sector_crc(&plan.directory), 0x4037);

        let again = LockPlan::new(0x0001, &plan.profile, &plan.directory, 11).unwrap();
        assert!(again.bindings.is_empty());
        assert!(again.entries.is_empty());
        assert_eq!(again.profile, plan.profile);
        assert_eq!(again.directory, plan.directory);
    }

    #[test]
    fn refuses_invalid_crcs_and_inactive_directory_entries() {
        let mut bad_profile = ORIGINAL;
        bad_profile[253] ^= 1;
        let mut bad_directory = DIRECTORY;
        bad_directory[253] ^= 1;
        assert!(matches!(
            LockPlan::new(0x0001, &bad_profile, &DIRECTORY, 11),
            Err(error) if error.contains("profile CRC does not verify")
        ));
        assert!(matches!(
            LockPlan::new(0x0001, &ORIGINAL, &bad_directory, 11),
            Err(error) if error.contains("profile directory CRC does not verify")
        ));
        for sector in [0x0003, 0x0006] {
            assert!(matches!(
                LockPlan::new(sector, &ORIGINAL, &DIRECTORY, 11),
                Err(error) if error.contains("has no enabled directory entry")
            ));
        }
    }
}
