# BareDeck drives the Stream Deck MK.2 from T3 Code (DivMode/baredeck). It is
# one app (BareDeck 0.4, ADR 0004): the deck, an icon in the menu bar and,
# when opened, a window that edits the deck. It replaced OpenDeck and its two
# Node plugins (T3 Code Status and Turnkey). Measured on this Mac: the 0.3
# headless deck used a 19 MB footprint, and 0.4 started hidden 28 MB (45–48 MB
# once the window has been opened and closed), against OpenDeck's 679–704 MB.
#
# It signs in to T3 Code with a token that activation issues with T3 Code's
# own CLI and writes, mode 0600, where the deck config points; the token never
# enters the Nix store or an argument list.
#
# The deck is the commented baredeck.toml beside this module, in this checkout.
# ~/.config/baredeck/deck.toml links to it, so opening BareDeck (installed here
# as BareDeck.app) edits it in place and the running deck shows every save at
# once. A save is an ordinary change to this repository: commit it like any
# other. start_at_login and token_file are read when Nix evaluates, so they
# take effect at the next rebuild.
{
  config,
  inputs,
  lib,
  local,
  pkgs,
  ...
}:
let
  home = config.home.homeDirectory;

  # BareDeck.app, laid out by the repository's own macos/bundle.sh, with
  # bin/baredeck linking to the program inside it. The agent below starts it
  # hidden (deck and menu bar icon); opening BareDeck.app shows the running
  # copy's window, which edits baredeck.toml.
  baredeck = pkgs.rustPlatform.buildRustPackage {
    pname = "baredeck";
    version = "${cargoToml.package.version}-${inputs.baredeck-src.shortRev}";
    src = inputs.baredeck-src;
    # The lock file from the pinned tree itself, so `nix flake update` moves
    # baredeck without a vendor hash to refresh.
    cargoLock.lockFile = "${inputs.baredeck-src}/Cargo.lock";
    # rsvg-convert renders the icon. iconutil is macOS's own and has no Nix
    # build, so a PATH entry holding only it reaches /usr/bin (builds on this
    # Mac run without the sandbox).
    nativeBuildInputs = [ pkgs.librsvg ];
    postInstall = ''
      mkdir -p "$TMPDIR/iconutil" "$out/Applications"
      ln -s /usr/bin/iconutil "$TMPDIR/iconutil/iconutil"
      PATH="$TMPDIR/iconutil:$PATH" sh "$src/macos/bundle.sh" "$out/bin/baredeck" "$out/Applications"
      ln -sf ../Applications/BareDeck.app/Contents/MacOS/baredeck "$out/bin/baredeck"
    '';
    meta.mainProgram = "baredeck";
  };
  cargoToml = builtins.fromTOML (builtins.readFile "${inputs.baredeck-src}/Cargo.toml");
  program = "${baredeck}/Applications/BareDeck.app/Contents/MacOS/baredeck";

  # The deck names its token as `~/…`, which baredeck resolves against HOME;
  # activation writes the token to the same place.
  tokenFile =
    assert lib.assertMsg (lib.hasPrefix "~/" deck.token_file)
      "baredeck.toml: token_file must start with ~/ so activation and baredeck agree on it";
    "${home}/${lib.removePrefix "~/" deck.token_file}";
  tokenDirectory = builtins.dirOf tokenFile;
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

  # The deck itself, layout, brightness and start at login, is the
  # commented baredeck.toml beside this module. Nix reads it here for
  # start_at_login and token_file; the deck and the app read the checkout's
  # copy through ~/.config/baredeck/deck.toml, which links to it.
  deck = builtins.fromTOML (builtins.readFile ./baredeck.toml);
  checkoutDeck =
    assert lib.assertMsg (
      local.projects ? nixconfig
    ) "baredeck: local.nix must set projects.nixconfig, the checkout the deck file links to";
    "${local.projects.nixconfig}/modules/home/baredeck.toml";
  deckLink = "${config.xdg.configHome}/baredeck/deck.toml";
  jq = lib.getExe pkgs.jq;
in
{
  # Home Manager copies BareDeck.app into ~/Applications/Home Manager Apps,
  # where Spotlight and Launchpad find it.
  home.packages = [ baredeck ];

  # The deck the app opens with no arguments, and the one the agent runs: a
  # link to baredeck.toml in the checkout rather than a store copy, so the app
  # can save it and the deck reloads it on its own. While another branch is
  # checked out there, the deck shows that branch's baredeck.toml.
  xdg.configFile."baredeck/deck.toml".source = config.lib.file.mkOutOfStoreSymlink checkoutDeck;

  # BareDeck waits for an unplugged deck by itself. Quit (menu bar icon or
  # window) exits 0 and stays quit until the next login; launchd starts it
  # again only after a crash, ThrottleInterval seconds later. While this
  # agent exists, the app's "Start when I log in" switch stays off and says
  # another login item starts BareDeck.
  launchd.agents.baredeck = {
    enable = deck.start_at_login or false;
    config = {
      ProgramArguments = [
        program
        "--hidden"
        "--config"
        deckLink
      ];
      RunAtLoad = true;
      KeepAlive.SuccessfulExit = false;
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

  # With start_at_login on, this configuration owns the login item. A login
  # item that the app (or 0.3's `baredeck service install`) added while it was
  # off (label io.github.divmode.baredeck) is stopped and removed, with a
  # message, so two copies never drive the deck.
  home.activation.baredeckOwnsLogin = lib.mkIf (deck.start_at_login or false) (
    lib.hm.dag.entryBetween [ "setupLaunchAgents" ] [ "writeBoundary" ] ''
      ownLoginItem=${lib.escapeShellArg "${home}/Library/LaunchAgents/io.github.divmode.baredeck.plist"}
      if [[ -f "$ownLoginItem" && -z "''${DRY_RUN:-}" ]]; then
        echo "baredeck: removing a login item the app installed ($ownLoginItem); this configuration starts baredeck at login" >&2
        /bin/launchctl bootout "gui/$(/usr/bin/id -u)/io.github.divmode.baredeck" 2>/dev/null || true
        /bin/rm -f "$ownLoginItem"
      fi
    ''
  );

  # Issues the token before the agent (re)loads, whether or not
  # start_at_login is on: the app and `baredeck run` use it too. A token lasts
  # a year and is reissued when its session is gone or has fewer than 30 days
  # left. baredeck reads the token file on every connect, so a renewal needs
  # no restart: the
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
              issued=$("$t3" auth session issue --ttl 365d --label BareDeck ${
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
