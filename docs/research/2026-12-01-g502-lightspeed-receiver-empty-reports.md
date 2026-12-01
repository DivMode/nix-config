# G502 X LIGHTSPEED receiver: endless empty keyboard reports

Date: 2026-12-01

## Answer

The Logitech LIGHTSPEED receiver `046d:c547` (the G502 X LIGHTSPEED mouse's
receiver, on a Mac Studio USB-A port) sends three **empty** input reports
on its keyboard interface every ~24 ms — 125 reports a second, forever,
whether or not the mouse is on. It is the receiver's own firmware, not the
mouse, not macOS, and not a fault in this unit.

macOS handles it correctly: an empty report changes no key state, so nothing
happens and nothing is stored. The only cost was Karabiner-Elements 17, which
grabbed that interface, turned each report into a "key_up" with no matching
key_down, dropped it, and logged
`drop unmatched momentary switch key_up before merged_input_event_queue insertion`
41–42 times a second, rotating `/var/log/karabiner/core_service.log` every
minute (0.7% CPU, log capped at 4 × 256 KB).

**Fix in this repository:** `modules/home/karabiner.nix` ignores that one
interface (`is_keyboard`, vendor 1133, product 50503). The mouse interface is a
separate device Karabiner does not modify, and the typing keyboard is the
Bluetooth Magic Keyboard, which stays grabbed and remapped. The log line went
from 41–42/s to 0/s. The 2022 Karabiner configuration (see
2026-08-12-logitech-karabiner-function-keys.md, entries 3 and 4) had ignored
this Logitech composite device too, so this is the second time it was needed.

**The only lever at the source** is Logitech firmware, which only Logitech
G HUB delivers (it updates mouse and LIGHTSPEED receiver together; the old
Firmware Update Tool is unmaintained). G HUB is declared in
`modules/darwin/homebrew.nix`. Nothing found says any firmware version stops
these reports. After a firmware update, re-measure with the probe below before
changing the Karabiner rule.

## Evidence (each observed, 2026-11-30 / 12-01)

- **Device identity.** `system_profiler SPUSBHostDataType`: the only receiver
  on the Mac is `USB Receiver`, vendor `0x046d`, product `0xc547`, location
  `0x10400000` on the Mac's own ASMedia USB controller (not the Studio
  Display hub). Logitech's G502 X LIGHTSPEED spec sheet lists its receiver as
  `VID_046D&PID_C547`. Over HID++ 2.0 (IRoot → DeviceName, feature index 3 on
  device index 1) the only paired device answered `G502 X LIGHTSPEED`; index 2
  returned error `0x08` (no device). The earlier note's guess of "Logi Bolt"
  for this receiver was wrong (Bolt is `c548`).
- **Raw reports.** Read in shared (non-seizing) mode with hidapi on the
  receiver's keyboard interface (usage page 1, usage 6), repeating every
  ~24 ms: `04 00` (report 4, system control), `03 00 00 00 00` (report 3,
  consumer), `01 00 … 00` (report 1, 16-byte NKRO keyboard bitmap). All
  zero: nothing pressed. The report descriptor confirms the IDs.
- **Not the mouse.** With the G502 X switched off (it stopped answering HID++),
  the receiver still sent exactly 125 reports/s for 40 s, the same as with the
  mouse on.
- **Not physical input.** `ioreg -c IOHIDSystem` `HIDIdleTime` kept rising
  while the log line continued: Karabiner seized the interface, so its reports
  never reached macOS's idle timer.
- **Where Karabiner drops them.** Karabiner-Elements v17.0.0,
  `src/apps/CoreService/include/core_service/daemon/device_grabber.hpp`:
  `hid_values_arrived` → `unbalanced_momentary_switch_event` logs the line for
  every key_up whose key_down it never saw. Karabiner's docs describe the same
  class of hardware ("sends unintented key up events regardless you do not
  touch the keys", e.g. Swiftpoint ProPoint); versions before 15.8.0 showed a
  "Device is ignored temporarily" alert for it instead of logging.
- **Bisected, not guessed.** Ignoring the receiver's keyboard interface → 0/s.
  Ignoring the Stream Deck → no change. `ignore_vendor_events = true` on the
  receiver → no change (the reports are on standard pages, not vendor pages).

## Things that looked related and were not

- The Stream Deck MK.2 was plugged in at 23:12:09, about when this was first
  noticed. Ignoring it changed nothing.
- `enable_cgeventtap_fallback` (Karabiner's event-tap path) is off by default and
  not set here; the drop is on the grabbed-HID path.
- LinearMouse issue #1394 (same `c547` receiver, macOS 27, intermittent 2 s
  input gaps) reproduces without LinearMouse and is about missing mouse events,
  not these reports. Worth checking if mouse stutter appears.

## Re-measuring

A throwaway Rust probe (crate `hidapi` 2 with feature `macos-shared-device`)
opens every `046d:c547` interface with `HidApi::device_list()` filtered on
vendor/product and `usage_page()/usage()`, sets non-blocking mode, and counts
or prints `read()` results per second. 125/s on usage page 1 usage 6 with the
mouse off means the receiver still does it. HID++ queries go to usage page
`0xff00` usage 1 as short reports `[0x10, device, feature, fn<<4|swid, p0, p1, p2]`;
replies arrive as `0x11` long reports on either `0xff00` interface. Build any
such probe under `membrake exec`.

Sources: Logitech G502 X LIGHTSPEED specification
(support.logi.com/hc/en-au/articles/7639086777111); Logitech G HUB and
LIGHTSPEED receiver firmware articles (support.logi.com/hc/en-us/articles/8493594492311,
/4412161429655); Karabiner-Elements "Device is ignored temporarily"
(karabiner-elements.pqrs.org/docs/manual/misc/ignored-temporarily/);
linearmouse/linearmouse#1394.
