# Application launcher hotkeys

`launchers.nix` turns off two macOS symbolic hotkeys and leaves every other
entry of the `AppleSymbolicHotKeys` dictionary alone:

- 64, **Show Spotlight search**, which releases Command–Space for Raycast.
- 65, **Show Finder search window**. Spotlight indexing stays on.

Raycast owns the other half of the binding. On a Mac in Apple Business the
profile sets it at Raycast's first launch (`../darwin/mdm/privacy.nix`).
Otherwise set **Raycast Hotkey** to Command–Space in Raycast Settings → General.

Everything else, such as command hotkeys, aliases and clipboard history
settings, lives in Raycast's encrypted database. Raycast offers no way to
declare it, and Nix must not edit that database. `new-mac.nix` copies it with
Raycast's own weekly backup instead:

- On the Studio, `share-with-new-macs` saves the newest backup and its key in
  1Password, at login and whenever Raycast writes one.
- On a new Mac, setup puts both where Raycast looks for them, before its first
  start. Raycast then opens its restore page after the setup window has closed.
  One press of **Restore** finishes it, without a password.

If the page closed first, run Raycast's **Restore Automatic Backup** command. A
Mac that already has backups of its own is left alone. The backup holds private
data and never belongs here.

Skydive, which the ChatGPT desktop app starts, offers to borrow the Spotlight
or Raycast hotkey and holds it from a background login item. `skydive.nix`
turns off ChatGPT's background start of Skydive and records a launchd disable
override for that login item. Whether the override keeps the helper from
loading at the next login has not been observed yet. ChatGPT can still open
Skydive through its update-sync path, which no setting controls.

After a rebuild, verify Command–Space opens Raycast and that System Settings →
Keyboard → Keyboard Shortcuts → Spotlight shows **Show Spotlight search** off.
