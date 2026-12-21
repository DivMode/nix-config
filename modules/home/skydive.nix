{ lib, ... }:
let
  # Skydive (OpenAI's voice computer-use app, shipped inside ~/.codex/skydive
  # and started by the ChatGPT desktop app) took Raycast's launcher hotkey on
  # 2026-12-20. Two things kept it running in the background, and with it the
  # hotkey, without the owner ever opening it:
  #
  #   1. The ChatGPT desktop app (bundle com.openai.codex) starts Skydive with
  #      itself unless `skydive.startWithChatGPT` reads "0". Its app.asar runs
  #      `defaults read com.openai.sky.dive skydive.startWithChatGPT` and
  #      starts Skydive when the key is missing or "1" (ChatGPT 26.1217).
  #   2. Skydive Helper, the login item com.openai.sky.dive.agent
  #      (SMAppService, so launchd shows it as "submitted by smd"), holds the
  #      shortcut through SkydiveSupport.CarbonHotKey and, in Skydive's own
  #      words, "keeps the shortcut after you quit". It started at login in
  #      the same second as Raycast and opened Skydive itself.
  #
  # Skydive's shortcut value cannot be declared instead: Skydive Helper is
  # sandboxed, so its settings sit in its container and app group, which
  # macOS privacy protection keeps from every other process. Skydive offers
  # to borrow whatever Spotlight or Raycast uses (it reads Spotlight's
  # symbolic hotkey and Raycast's raycastGlobalHotkey). Which key it held on
  # 2026-12-20 was not read back, because it sits in that same protected
  # storage. Keeping Skydive out of the background means it holds no global
  # shortcut unless it is opened on purpose.
  label = "com.openai.sky.dive.agent";
in
{
  targets.darwin.defaults."com.openai.sky.dive"."skydive.startWithChatGPT" = false;

  # launchctl(1): a disabled service "cannot be loaded in the specified
  # domain until it is once again enabled. This state persists across boots".
  # The override is keyed by label in launchd's disabled database, so an
  # update to Skydive does not clear it. This only records the override; it
  # does not stop a helper that is already running.
  home.activation.disableSkydiveHelper = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    domain="gui/$(/usr/bin/id -u)"
    if ! /bin/launchctl print-disabled "$domain" | /usr/bin/grep -Fq '"${label}" => disabled'; then
      run /bin/launchctl disable "$domain/${label}"
    fi
  '';
}
