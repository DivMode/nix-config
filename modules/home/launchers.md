# Application launcher hotkeys

Home Manager disables only macOS symbolic hotkey 64, **Show Spotlight search**,
which releases Command–Space. Spotlight indexing and Finder's separate search
shortcut remain enabled. The activation deliberately updates one nested entry
instead of replacing the complete `AppleSymbolicHotKeys` dictionary.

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
