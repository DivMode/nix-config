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
grabbed that interface and logged
`drop unmatched momentary switch key_up before merged_input_event_queue insertion`
41–42 times a second, rotating `/var/log/karabiner/core_service.log` every
minute (0.7% CPU, log capped at 4 × 256 KB).

Two separate measurements, not one: the receiver sends 125 raw reports a
second (three per ~24 ms cycle); Karabiner logged 41–42 lines a second (one
per cycle). Which of the three report IDs produces the unmatched key_up was not
traced. When re-checking after a firmware update, measure both, and note that
the deployed ignore rule hides the second: the raw rate needs no change (the
probe reads the interface ungrabbed), but the log rate is only comparable with
the 41–42/s baseline while Karabiner grabs the receiver, so remove the
`devices` rule for that one measurement and restore it afterwards.

**Fix in this repository:** `modules/home/karabiner.nix` ignores that one
interface (`is_keyboard`, vendor 1133, product 50503). The mouse interface is a
separate device Karabiner does not modify, and the typing keyboard is the
Bluetooth Magic Keyboard, which stays grabbed and remapped. The log line went
from 41–42/s to 0/s. The 2022 Karabiner configuration (see
2026-08-12-logitech-karabiner-function-keys.md, entries 3 and 4) had ignored
this Logitech composite device too, so this is the second time it was needed.

**The only lever at the source** is Logitech firmware, which only Logitech
G HUB delivers (it updates mouse and LIGHTSPEED receiver together; the old
Firmware Update Tool is unmaintained). On 2026-12-01 G HUB reported the
firmware up to date, and it was then removed (see the note at the
`elgato-stream-deck` entry in `modules/darwin/homebrew.nix` for how to bring it
back temporarily). Nothing found says any firmware version stops these reports. After a firmware update, re-measure with the probe below before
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

## Mouse speed "dropping sometimes" (separate problem, same mouse)

**What works (measured):** all five DPI levels in onboard profile 1 set to 3200
(default index left at the factory 2), the DPI-shift/up/down and profile-cycle
buttons disabled, and profile 2 disabled. Switched off and on (01:14:41 → 01:14:46)
the mouse woke at a live 3200 DPI, and held 3200 for all 198 readings of a
20-minute log. Check it with `g502-onboard status` ("Live DPI").

**Measured causes of the drops:** the profile's DPI up/down and DPI-shift
buttons (live DPI found at 1200 after presses), a profile-cycle button into a
second factory profile whose DPI buttons were still active, and, after every
profile write and every power-on, the firmware starting at a level other than
the one the default-index byte names (it woke at 1200 with that byte reading 4).
Why the firmware starts at 1200 is unknown. With every level at 3200, it does
not matter. macOS and LinearMouse store no pointer speed here
(`com.apple.mouse.scaling` unset; `linearmouse.json` only reverses wheel
direction), so nothing on the Mac changed it.

The profile as found: sector `0x0001` (HID++ OnboardProfiles `0x8100`, format 3),
DPI table `[800, 1200, 1600, 2400, 3200]`, default index 2 (1600). While G HUB ran
with Onboard Memory Mode off, the mouse was in **host** mode (mode byte 2),
driven by software on this Mac rather than its own memory.

The steps below are the record of the experiments, in order. The first one,
the default-index write, persisted but did NOT set the live DPI; see
"Correction" below.

First experiment, 2026-12-01: Onboard Memory Mode on in G HUB (mode byte 1), then profile 1's
byte 1 (default DPI index) written 2 → 4 (3200) over HID++ `memoryAddrWrite` /
`memoryWrite` / `memoryWriteEnd`, sector CRC-CCITT (poly 0x1021, init 0xFFFF,
over 253 bytes, stored big-endian in the last two of 255) recomputed
(`a498` → `3fde`), read back identical, profile reloaded. The write was gated on
the computed CRC of the read sector equalling the stored one. Gotcha: every
HID++ reply arrives on BOTH `0xff00` handles (usage 1 and 2); read replies from
one handle only or each answer is consumed by the next request.

The onboard profile lives in the mouse: it needs no software running, survives
power cycles, and works on any computer. Nothing on this Mac writes it —
LinearMouse only changes pointer and scroll handling on the Mac and never
writes the mouse's memory, and G HUB (whose agent had put the mouse in host
mode) was removed after Onboard Memory Mode was set. NOTE: the default-index
write described above persisted (byte 1 read back as 4 after power-on), but the
firmware did not start at that level — see "Correction" below for
the procedure that works (every DPI level set to the target, `g502-onboard
set-dpi`). Whatever method is used, verify the LIVE DPI after switching the
mouse off and on, not only the profile bytes. Through G HUB it is easy to
change only G HUB's host profile: per Logitech, Onboard Memory Mode must be on
and the profile must be saved to the mouse's onboard slot
(support.logi.com/hc/en-us/articles/6505257646743).

DPI buttons, same day: the profile bound slot 5 to DPI shift (800 while held),
slot 10 to DPI up and slot 11 to DPI down (the owner found the G6 and G7
buttons changing DPI; the exact G-label-to-slot mapping was not traced).
Accidental presses had left the live DPI
at 1200. All three were set to binding type 0xFF (disabled; libratbag
`HIDPP20_BUTTON_DISABLED`) with the same CRC-gated write (`3fde` → `3ced`),
so the DPI now changes only through a deliberate profile write.

Second profile, same day: the DPI dropped to 1200 again with those buttons
disabled. Observed: the live DPI does not change on a profile reload
(`setCurrentProfile`) and held 3200 for 60 s untouched. The trigger of this drop
was not captured; the later power-cycle measurement (see "Correction") shows
a profile load can itself start at 1200, so it may have been that. The profile directory
(sector `0x0000`, 4-byte entries: sector BE16, enabled flag, `ff`) had factory
profiles 1 and 2 enabled, and both bound slot 9 to "profile cycle" (special
`0x0a`). Profile 2 (500 Hz, default 1600) still had DPI up/down active, and a
DPI level set there carries back into profile 1. Fix: profile 1 slot 9
disabled (CRC `3ced` → `309f`) and directory entry 2's enabled flag `01` → `00`
(directory CRC `8232` → `4037`). The mouse now has one profile and no button
that changes DPI or profile. Bindings disabled in profile 1: slots 5 (DPI
shift), 9 (profile cycle), 10 (DPI up), 11 (DPI down).

## Correction: the default byte is NOT what the firmware applies

Changing byte 1 (default index 2 → 4) did not fix the drops. Logged on
2026-12-01: after every profile write, and after switching the mouse off and on
(off 01:11:00, on 01:11:06), the live DPI was 1200 even with byte 1 = 4 and
every DPI/profile button disabled. Why the firmware lands on 1200 is not known.
What works, verified by a power cycle (off 01:14:41, on 01:14:46, woke at
3200): set all five DPI levels to 3200 (bytes 3..13 = `80 0c` × 5) and byte 1
back to the factory 2 (profile CRC `309f` → `2aea`). Whatever level the
firmware starts at is 3200. With the DPI buttons disabled the other levels
have no use. The `g502-onboard` CLI (modules/home/g502-onboard) does this with
`set-dpi <DPI>`, and the button/profile lock with `lock`.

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
mouse off means the receiver still does it. HID++ requests with up to three
parameter bytes go to usage page `0xff00` usage 1 as short reports
`[0x10, device, feature, fn<<4|swid, p0, p1, p2]`. Requests with more —
`memoryRead` (sector BE16 + offset BE16) and the memory writes — go to usage 2
as 20-byte long reports `[0x11, device, feature, fn<<4|swid, p0..p15]`
(libratbag `src/hidpp20.c`, onboard profiles). Replies arrive as `0x11` long
reports on BOTH `0xff00` interfaces; read only usage 2. Build any such probe
under `membrake exec`.

Sources: Logitech G502 X LIGHTSPEED specification
(support.logi.com/hc/en-au/articles/7639086777111); Logitech G HUB and
LIGHTSPEED receiver firmware articles (support.logi.com/hc/en-us/articles/8493594492311,
/4412161429655); Karabiner-Elements "Device is ignored temporarily"
(karabiner-elements.pqrs.org/docs/manual/misc/ignored-temporarily/);
linearmouse/linearmouse#1394.
