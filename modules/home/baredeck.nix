# baredeck drives the Stream Deck MK.2 from T3 Code (DivMode/baredeck). It is
# one headless Rust process that replaced OpenDeck and its two Node plugins
# (T3 Code Status and Turnkey): measured on this Mac on 2026-12-03, 18–19 MB
# and no measurable CPU idle, 0.15% of a core while a key blinks, against
# OpenDeck's 679–704 MB and 1.8–4.0%.
#
# It reads T3 Code with an orchestration:read token that activation issues
# with T3 Code's own CLI and writes, mode 0600, where the deck config points;
# the token never enters the Nix store or an argument list.
{
  config,
  inputs,
  lib,
  pkgs,
  ...
}:
let
  home = config.home.homeDirectory;

  baredeck = pkgs.rustPlatform.buildRustPackage {
    pname = "baredeck";
    version = "0.1.0-${inputs.baredeck-src.shortRev}";
    src = inputs.baredeck-src;
    # The lock file from the pinned tree itself, so `nix flake update` moves
    # baredeck without a vendor hash to refresh.
    cargoLock.lockFile = "${inputs.baredeck-src}/Cargo.lock";
    meta.mainProgram = "baredeck";
  };

  tokenDirectory = "${home}/.config/baredeck";
  tokenFile = "${tokenDirectory}/token";
  # The T3 Code session the token belongs to, so a rebuild can tell when it
  # was revoked (T3 Code's "Revoke others") or is about to expire.
  sessionFile = "${tokenDirectory}/session-id";

  # The 15 keys, five per row. Slice 2 of DivMode/baredeck#1 fills the empty
  # keys with T3 Code controls (new thread, model, effort, continue, plan).
  # The desktop app serves on 3773 by default (apps/desktop/src/app/DesktopApp.ts).
  deckConfig = (pkgs.formats.toml { }).generate "baredeck.toml" {
    origin = "http://127.0.0.1:3773";
    token_file = tokenFile;
    brightness = 60;
    keys = [
      {
        type = "count";
        state = "working";
      }
      {
        type = "count";
        state = "needs";
      }
      {
        type = "count";
        state = "plan";
      }
      { type = "unseen"; }
      {
        type = "count";
        state = "failed";
      }

      { type = "overview"; }
      { type = "most-urgent"; }
      { type = "empty"; }
      { type = "empty"; }
      { type = "empty"; }

      { type = "empty"; }
      { type = "empty"; }
      {
        type = "weekly-limit";
        provider = "codex";
      }
      {
        type = "weekly-limit";
        provider = "claudeAgent";
      }
      # Gemini limits reach T3 Code only through a CLIProxyAPI usage source
      # (apps/server/src/usage/UsageLimitSources.ts), and there is no
      # Antigravity account in it.
      { type = "empty"; }
    ];
  };
  jq = lib.getExe pkgs.jq;
in
{
  # baredeck exits when the deck is unplugged or T3 Code's socket reader
  # stops for good; launchd starts it again. While no deck is attached that
  # is one failed start every ThrottleInterval, not a busy loop.
  launchd.agents.baredeck = {
    enable = true;
    config = {
      ProgramArguments = [
        (lib.getExe baredeck)
        "run"
        "--config"
        "${deckConfig}"
      ];
      RunAtLoad = true;
      KeepAlive = true;
      ThrottleInterval = 30;
      ProcessType = "Interactive";
      EnvironmentVariables = {
        PATH = "/usr/bin:/bin:/usr/sbin:/sbin";
        HOME = home;
      };
      StandardOutPath = "${home}/Library/Logs/baredeck.log";
      StandardErrorPath = "${home}/Library/Logs/baredeck.log";
    };
  };

  # Issues the token before the agent (re)loads. A token lasts a year and is
  # reissued when its session is gone or has fewer than 30 days left. baredeck
  # reads the token file on every connect, so a renewal needs no restart: the
  # replaced session is revoked at once, T3 Code drops the socket, and
  # baredeck reconnects with the new token.
  home.activation.baredeckToken =
    lib.hm.dag.entryBetween [ "setupLaunchAgents" ] [ "writeBoundary" ]
      ''
        t3=${lib.escapeShellArg "${home}/.t3/bin/t3"}
        tokenFile=${lib.escapeShellArg tokenFile}
        sessionFile=${lib.escapeShellArg sessionFile}
        if [[ ! -x "$t3" ]]; then
          echo "warning: T3 Code's t3 command is missing ($t3); open T3 Code once, then rebuild, to sign baredeck in" >&2
        else
          renew=0
          [[ -s "$tokenFile" && -s "$sessionFile" ]] || renew=1
          # When the session list cannot be read, nothing is renewed on its account.
          if (( ! renew )) && sessions=$("$t3" auth session list --json 2>/dev/null); then
            renewBefore=$(( $(/bin/date +%s) + 30 * 86400 ))
            printf '%s' "$sessions" | ${jq} -e --arg id "$(/bin/cat "$sessionFile")" --argjson before "$renewBefore" '
              any(.[]; .sessionId == $id
                and ((.expiresAt | sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601) > $before))' >/dev/null || renew=1
          fi
          if (( renew )); then
            echo "baredeck: issuing a T3 Code token"
            if [[ -z "''${DRY_RUN:-}" ]]; then
              (
                umask 077
                /bin/mkdir -p ${lib.escapeShellArg tokenDirectory}
                issued=$("$t3" auth session issue --ttl 365d --label baredeck --scope orchestration:read --json)
                # The token reaches the file through jq's stdout, never an argument.
                printf '%s' "$issued" | ${jq} -er .token > "$tokenFile.new"
                /bin/mv "$tokenFile.new" "$tokenFile"
                previous=$(/bin/cat "$sessionFile" 2>/dev/null || true)
                printf '%s' "$issued" | ${jq} -er .sessionId > "$sessionFile"
                if [[ -n "$previous" ]]; then
                  "$t3" auth session revoke "$previous" >/dev/null 2>&1 || true
                fi
              )
            fi
          fi
        fi
      '';

  # OpenDeck's two plugins kept their T3 Code tokens here, written by the
  # retired opendeck-deck.nix. Their sessions were revoked when baredeck took
  # over (2026-12-03), so the files are dead weight that still look like
  # credentials. Only these two directories, which only that module created.
  home.activation.retireOpenDeckTokens = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
    for retired in ${lib.escapeShellArg "${home}/.config/opendeck-t3-code-status"} \
        ${lib.escapeShellArg "${home}/.config/opendeck-turnkey"}; do
      if [[ -d "$retired" ]]; then
        run /bin/rm -rf "$retired"
      fi
    done
  '';
}
