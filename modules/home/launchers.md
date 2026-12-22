# Launcher and screenshot hotkeys

`launchers.nix` declares three macOS symbolic hotkeys and leaves every other
entry of the `AppleSymbolicHotKeys` dictionary alone:

- 64, **Show Spotlight search**: off, which releases Command–Space for Raycast.
- 65, **Show Finder search window**: off. Spotlight indexing stays on.
- 31, **Copy picture of selected area to the clipboard**: Command–Shift–2.

Raycast owns the other half of the binding. In Raycast Settings → General, set
**Raycast Hotkey** to Command–Space. Raycast stores this setting in its encrypted
application database and provides no supported command-line or plain-preference
interface for it. Nix must not edit that database. Raycast's encrypted
`.rayconfig` export can transfer hotkeys, but it is mutable application data—not
public declarative configuration.

Skydive, which the ChatGPT desktop app starts, offers to borrow the Spotlight
or Raycast hotkey and holds it from a background login item. `skydive.nix`
turns off ChatGPT's background start of Skydive and records a launchd disable
override for that login item. Whether the override keeps the helper from
loading at the next login has not been observed yet. ChatGPT can still open
Skydive through its update-sync path, which no setting controls.

After a rebuild, verify Command–Space opens Raycast and that System Settings →
Keyboard → Keyboard Shortcuts → Spotlight shows **Show Spotlight search** off.
