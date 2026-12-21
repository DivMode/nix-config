{ lib, ... }:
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
  #      No setting covers that path.
  #
  # Skydive's shortcut value is not declared here. It is not in
  # com.openai.sky.dive, and Skydive Helper is sandboxed, so its own
  # preferences are in its container, which was not read. Where Skydive
  # stores the shortcut, and which key it held on 2026-12-20, were not
  # established. Skydive offers to borrow whatever Spotlight or Raycast uses
  # (it reads Spotlight's symbolic hotkey and Raycast's raycastGlobalHotkey).
  label = "com.openai.sky.dive.agent";
in
{
  targets.darwin.defaults."com.openai.sky.dive"."skydive.startWithChatGPT" = false;

  # launchctl(1): a disabled service "cannot be loaded in the specified
  # domain until it is once again enabled. This state persists across boots".
  # This only records the override; it does not stop a helper that is
  # already running. Whether launchd keeps an SMAppService login item that
  # Background Task Management still lists as allowed from loading at the
  # next login, or after Skydive registers it again, has not been observed
  # yet.
  home.activation.disableSkydiveHelper = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    domain="gui/$(/usr/bin/id -u)"
    if ! /bin/launchctl print-disabled "$domain" | /usr/bin/grep -Fq '"${label}" => disabled'; then
      run /bin/launchctl disable "$domain/${label}"
    fi
  '';
}
