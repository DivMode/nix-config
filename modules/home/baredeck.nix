# baredeck drives the Stream Deck MK.2 from T3 Code (DivMode/baredeck). It is
# one headless Rust process that replaced OpenDeck and its two Node plugins
# (T3 Code Status and Turnkey): measured on this Mac on 2026-12-03, 18–19 MB
# and no measurable CPU idle, 0.15% of a core while a key blinks, against
# OpenDeck's 679–704 MB and 1.8–4.0%.
#
# It signs in to T3 Code with a token that activation issues with T3 Code's
# own CLI and writes, mode 0600, where the deck config points; the token never
# enters the Nix store or an argument list.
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
  # Replaced sessions T3 Code still lists, one ID per line.
  pendingRevocations = "${tokenDirectory}/revoke-pending";
  # orchestration:read for the status keys; orchestration:operate for the
  # control keys (new thread, model, effort, continue, plan), the scope
  # Turnkey had (apps/server/src/auth/RpcAuthorization.ts). A token whose
  # session has other scopes is replaced at the next rebuild.
  tokenScopes = [
    "orchestration:read"
    "orchestration:operate"
  ];

  # The 15 keys, five per row, as the OpenDeck layout had them.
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
      { type = "new"; }
      { type = "model"; }
      { type = "effort"; }

      {
        type = "send";
        template = "continue";
      }
      { type = "plan"; }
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
  # replaced session is revoked, T3 Code drops the socket, and baredeck
  # reconnects with the new token.
  #
  # A replaced session goes on a pending list before its ID is overwritten,
  # and leaves the list only once T3 Code no longer lists it, so a revocation
  # that fails (T3 Code busy, say) is retried by the next rebuild.
  #
  # The same list retires OpenDeck's two plugins, whose tokens the removed
  # opendeck-deck.nix wrote: their sessions are queued for revocation, then
  # their token directories and the plugin copies it installed (marked
  # .nix-config-managed) are removed. Other OpenDeck data stays.
  home.activation.baredeckToken =
    lib.hm.dag.entryBetween [ "setupLaunchAgents" ] [ "writeBoundary" ]
      ''
        t3=${lib.escapeShellArg "${home}/.t3/bin/t3"}
        tokenFile=${lib.escapeShellArg tokenFile}
        sessionFile=${lib.escapeShellArg sessionFile}
        pending=${lib.escapeShellArg pendingRevocations}
        if [[ ! -x "$t3" ]]; then
          echo "warning: T3 Code's t3 command is missing ($t3); open T3 Code once, then rebuild, to sign baredeck in" >&2
        elif [[ -z "''${DRY_RUN:-}" ]]; then
          (
            umask 077
            /bin/mkdir -p ${lib.escapeShellArg tokenDirectory}

            for retired in ${lib.escapeShellArg "${home}/.config/opendeck-t3-code-status"} \
                ${lib.escapeShellArg "${home}/.config/opendeck-turnkey"}; do
              [[ -d "$retired" ]] || continue
              if [[ -s "$retired/session-id" ]]; then
                { /bin/cat "$retired/session-id"; echo; } >> "$pending"
              fi
              /bin/rm -rf "$retired"
            done
            for plugin in ${lib.escapeShellArg "${home}/Library/Application Support/opendeck/plugins"}/*/; do
              if [[ -f "$plugin.nix-config-managed" ]]; then
                /bin/rm -rf "$plugin"
              fi
            done

            renew=0
            [[ -s "$tokenFile" && -s "$sessionFile" ]] || renew=1
            # When the session list cannot be read, nothing is renewed on its account.
            if (( ! renew )) && sessions=$("$t3" auth session list --json 2>/dev/null); then
              renewBefore=$(( $(/bin/date +%s) + 30 * 86400 ))
              printf '%s' "$sessions" | ${jq} -e --arg id "$(/bin/cat "$sessionFile")" --argjson before "$renewBefore" \
                --argjson scopes ${lib.escapeShellArg (builtins.toJSON tokenScopes)} '
                any(.[]; .sessionId == $id
                  and ((.scopes | sort) == ($scopes | sort))
                  and ((.expiresAt | sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601) > $before))' >/dev/null || renew=1
            fi
            if (( renew )); then
              echo "baredeck: issuing a T3 Code token"
              issued=$("$t3" auth session issue --ttl 365d --label baredeck ${
                lib.concatMapStringsSep " " (scope: "--scope ${scope}") tokenScopes
              } --json)
              # The token reaches the file through jq's stdout, never an argument.
              # Both files are written before either replaces the old pair, so
              # a failed write cannot install a token whose session goes
              # unrecorded. The old session is queued only once the new pair
              # is in place, so a failure never queues the live one.
              printf '%s' "$issued" | ${jq} -er .token > "$tokenFile.new"
              printf '%s' "$issued" | ${jq} -er .sessionId > "$sessionFile.new"
              replaced=""
              [[ -s "$sessionFile" ]] && replaced=$(/bin/cat "$sessionFile")
              /bin/mv "$tokenFile.new" "$tokenFile"
              /bin/mv "$sessionFile.new" "$sessionFile"
              if [[ -n "$replaced" ]]; then
                printf '%s\n' "$replaced" >> "$pending"
              fi
            fi

            if [[ -s "$pending" ]]; then
              for id in $(/bin/cat "$pending"); do
                "$t3" auth session revoke "$id" >/dev/null 2>&1 || true
              done
              if sessions=$("$t3" auth session list --json 2>/dev/null); then
                # Keep only the IDs T3 Code still lists.
                printf '%s' "$sessions" | ${jq} -r --rawfile ids "$pending" '
                  ($ids | split("\n") | map(select(. != ""))) as $wanted
                  | [.[].sessionId | select(. as $id | $wanted | index($id))] | .[]' > "$pending.new"
                /bin/mv "$pending.new" "$pending"
                if [[ -s "$pending" ]]; then
                  echo "warning: baredeck: T3 Code sessions not yet revoked, retried next rebuild: $(/usr/bin/tr '\n' ' ' < "$pending")" >&2
                else
                  /bin/rm -f "$pending"
                fi
              fi
            fi
          )
        fi
      '';
}
