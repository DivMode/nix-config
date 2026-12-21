{ lib, pkgs, ... }:
let
  # Skydive (OpenAI's voice computer-use app, shipped inside ~/.codex/skydive
  # and started by the ChatGPT desktop app) took Raycast's launcher hotkey on
  # 2026-12-20. Two launch paths kept it running in the background, and with
  # it the hotkey, without the owner opening it:
  #
  #   1. Skydive Helper, the login item com.openai.sky.dive.agent
  #      (SMAppService, so launchd shows it as "submitted by smd"), holds the
  #      shortcut through SkydiveSupport.CarbonHotKey and, in Skydive's own
  #      words, "keeps the shortcut after you quit". It started at login in
  #      the same second as Raycast and opened Skydive itself.
  #   2. The ChatGPT desktop app (bundle com.openai.codex, 26.1215) starts
  #      Skydive in the background at desktop start when
  #      `defaults read com.openai.sky.dive skydive.startWithChatGPT` prints
  #      nothing or "1". That check covers only its "background" start. When
  #      the bundled Skydive declares SkydiveSupportsWorkspaceLaunch, as the
  #      bundled Skydive 26.1217 does, ChatGPT's reconcile takes its "sync"
  #      path instead and can open Skydive without reading the preference.
  #      No setting covers that path, so Skydive's own shortcut is moved off
  #      Command-Space below as well.
  label = "com.openai.sky.dive.agent";

  # Skydive's launcher shortcut is what actually held Command-Space. Skydive
  # keeps it in the com.openai.Tinysky domain, not com.openai.sky.dive, as
  # JSON in a data value. Read back on 2026-12-20 (written 2026-12-14):
  #   defaults export com.openai.Tinysky - \
  #     | plutil -extract 'skydive\.launcherShortcut' raw -o - - | base64 -d
  #   {"keyCode":49,"modifiers":1048576,"key":"Space"}
  # keyCode 49 is Space and 1048576 is NSEvent.ModifierFlags.command. With
  # that value, a synthetic Command-Space opened the "Skydive Launcher"
  # window instead of Raycast. The declared value keeps that shape with
  # Control (262144), Option (524288) and Command (1048576):
  # Control-Option-Command-Space. Every nearer choice is taken on this Mac:
  # Control-Space and Control-Option-Space switch input sources (symbolic
  # hotkeys 60 and 61), Control-Command-Space is the character viewer,
  # Hyper-Space (Control-Option-Command-Shift, ./karabiner.nix) opens T3
  # Code and needs Shift, so it does not match this key, and a synthetic
  # Command-Shift-Space opened macOS's screencaptureui on 2026-12-20. A
  # synthetic Control-Option-Command-Space with Skydive closed opened no
  # window at all. With Skydive started through `open codex://skydive`, an
  # exclusive Carbon RegisterEventHotKey probe for that key returned -9878
  # (already held), and with Skydive closed it registered freely, so
  # Skydive registers the key. A synthetic press with Skydive running
  # showed no new on-screen window; a real key press was not tested.
  launcherShortcut = pkgs.writeText "skydive-launcher-shortcut.json" ''{"keyCode":49,"modifiers":1835008,"key":"Space"}'';
in
{
  targets.darwin.defaults."com.openai.sky.dive"."skydive.startWithChatGPT" = false;

  # Written only when the stored bytes differ, so a rebuild touches nothing
  # once the shortcut is right. `defaults write -data` takes hex.
  home.activation.skydiveLauncherShortcut = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    current=$(/usr/bin/defaults export com.openai.Tinysky - 2>/dev/null \
      | /usr/bin/plutil -extract 'skydive\.launcherShortcut' raw -o - - 2>/dev/null || true)
    if [[ $current != "$(/usr/bin/base64 < ${launcherShortcut})" ]]; then
      run /usr/bin/defaults write com.openai.Tinysky skydive.launcherShortcut \
        -data "$(/usr/bin/xxd -p -c 256 ${launcherShortcut})"
    fi
  '';

  # launchctl(1): a disabled service "cannot be loaded in the specified
  # domain until it is once again enabled. This state persists across boots".
  # The override does not stop a helper that is already running: on
  # 2026-12-20 the label was disabled at 21:48 while the helper started at
  # login at 21:32 stayed loaded (`launchctl list` still showed its pid) and
  # Command-Space stayed held by another process (an exclusive Carbon
  # RegisterEventHotKey probe returned eventHotKeyExistsErr, -9878). So the
  # helper is also booted out whenever it is disabled yet loaded. That is
  # true only right after the disable or if it was loaded again anyway, so
  # an ordinary rebuild touches nothing.
  home.activation.disableSkydiveHelper = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    domain="gui/$(/usr/bin/id -u)"
    if ! /bin/launchctl print-disabled "$domain" | /usr/bin/grep -Fq '"${label}" => disabled'; then
      run /bin/launchctl disable "$domain/${label}"
    fi
    if /bin/launchctl print "$domain/${label}" >/dev/null 2>&1; then
      run /bin/launchctl bootout "$domain/${label}"
    fi
  '';
}
