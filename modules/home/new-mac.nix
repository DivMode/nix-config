# What a new Mac takes over from the Studio, so that its owner sets nothing up
# again: Raycast's settings, and links to the Studio's T3 server that need no
# account. The Studio keeps both ready in 1Password, and the new Mac fetches them
# through Connect. And it opens the two places where only a person can allow
# something. ./login-apps.nix runs these scripts.
{
  config,
  lib,
  local,
  pkgs,
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };

  scripts = lib.fileset.toSource {
    root = ../../scripts;
    fileset = lib.fileset.unions [
      ../../scripts/onepassword-connect-note.py
      ../../scripts/onepassword_connect.py
    ];
  };

  # Private data: both notes and their copies here are only for this user.
  common = ''
    umask 077
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    vault=${lib.escapeShellArg (local.onePassword.vault or "")}
    note() {
      timeout 60 ${pkgs.python3}/bin/python3 -I ${scripts}/onepassword-connect-note.py \
        ${lib.escapeShellArg config.nixConfig.secrets.onePassword.connect.envPath} "$@"
    }
  '';
  raycastNote = "nix-config Raycast settings";
  t3Note = "nix-config T3 links";
  # The mini and the laptop are both travel-mac, so each has a note of its own. In a
  # shared one, the later offer would replace a link that the Studio has not used yet.
  t3BackNotes = {
    mini = "nix-config T3 link to the travel Mac";
    laptop = "nix-config T3 link to the travel laptop";
  };
  t3BackNote = if local.laptop or false then t3BackNotes.laptop else t3BackNotes.mini;

  # Reads the first link into $link, and the address in it into $address. It works once,
  # so it then has to go off the list. The checklist knows the Studio by the address
  # (reached_studio in ../../bootstrap/progress/src/bin/setup-checklist/checks.rs).
  firstLink = ''
    note get "$vault" "${t3Note}" "$work/t3"
    link=$(sed -n 1p "$work/t3")
    if [[ $link != "t3code://pair?"* ]]; then
      echo "No T3 link is left in 1Password." >&2
      exit 1
    fi
    # T3 wants the address and the code of https://ADDRESS/pair#token=CODE. They go
    # through a pipe, because every program can read another one's arguments.
    jq -Rr 'sub("^.*[?]pairingUrl="; "") | @urid | sub("/pair#token="; " ")' <<< "$link" > "$work/studio"
    read -r address _ < "$work/studio"
    mkdir -p "$HOME/.local/state/nix-config"
    echo "$address" > "$HOME/.local/state/nix-config/t3-studio"
  '';
  dropLink = ''
    { sed 1d "$work/t3"; echo "Used up."; } > "$work/rest"
    note save "$vault" "${t3Note}" "$work/rest" > /dev/null || true
  '';

  # Links this Mac's T3 to the one whose address and code come on standard input. T3
  # sends the code only when that Mac answers, so an unused link stays good.
  linkTo = ''
    link_to() {
      said=$("$t3" environment link --from - --access full-access) ||
        [[ $said == *": code refused: "* ]]
    }
  '';

  # Raycast's own weekly backups (its backend/index.mjs, 2.18.1), below the home
  # directory. Each one holds every setting, hotkey and extension. backup.key
  # opens them, so nobody types a password.
  backups = "Library/Application Support/.com.raycast.macos.backups/rayconfig";

  # What makes this Mac the same one to T3 after a reset: its key, its place in the
  # owner's T3 account and its ID. A free account has three places, and it keeps
  # counting a Mac that was erased: on 2026-12-24 two of the three were this Mac's own
  # past, so it got no address. T3 0.1.17 reads these files at every start and asks for
  # a new tunnel itself when the saved one is gone (CloudLink.ts and the relay's
  # ManagedEndpointProvider.ts). The ID comes last: while it is missing, the restore can
  # start over. The checklist (../../bootstrap/progress/src/bin/setup-checklist/checks.rs)
  # also tells by it that the account is one from before a reset. A Mac's serial number
  # outlives a reset, and keeps two Macs apart.
  identityFiles = lib.concatStringsSep " " (
    map (name: "secrets/cloud-${name}.bin") [
      "link-ed25519-key-pair"
      "mint-ed25519-public-key"
      "relay-url"
      "relay-issuer"
      "relay-environment-credential"
      "endpoint-runtime-config"
      "publish-agent-activity"
      "linked-user-id"
    ]
    ++ [ "environment-id" ]
  );
  identity = ''
    t3data="$HOME/.t3/userdata"
    serial=$(/usr/sbin/ioreg -rd1 -c IOPlatformExpertDevice |
      sed -n 's/.*"IOPlatformSerialNumber" = "\(.*\)"$/\1/p')
    [[ -n $serial ]]
    identity="nix-config T3 identity of $serial"
  '';

  # On the travel Mac: save them whenever they changed.
  keepT3 = shell.writeShellApplication {
    name = "keep-t3-identity";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      ${common}
      ${identity}
      cd "$t3data"
      # Not linked yet, or the account refused the link.
      if [[ ! -e secrets/cloud-linked-user-id.bin || -e secrets/cloud-link-revoked.bin ]]; then exit 0; fi
      for file in ${identityFiles}; do
        # Only there if its owner has chosen about notifications on other devices.
        if [[ $file == */cloud-publish-agent-activity.bin && ! -e $file ]]; then continue; fi
        data=$(base64 -w 0 "$file")
        echo "$file $data"
      done > "$work/now"
      saved=$(note list "$identity")
      if [[ -n $saved ]]; then note get "$vault" "$identity" "$work/saved"; fi
      if cmp -s "$work/saved" "$work/now"; then exit 0; fi
      note save "$vault" "$identity" "$work/now" > /dev/null
    '';
  };

  # On the Studio: use the link that a travel Mac has saved in the note with this
  # title (offerLink below), so that agents here can work there.
  useOffer = shell.writeShellApplication {
    name = "use-offered-link";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      title=$1
      ${common}
      t3="$HOME/.local/bin/t3"
      ${linkTo}
      saved=$(note list "$title")
      if [[ -z $saved ]]; then exit 0; fi
      note get "$vault" "$title" "$work/back"
      if ! grep -q '^https:' "$work/back"; then
        echo "$title: $(< "$work/back")"
        exit 0
      fi
      # The travel Mac offers a link only when it has none from here. After a reset it
      # has the same ID, and T3 would keep the old link, which no longer works. A link
      # that is newer than the offer does work.
      read -r address _ < "$work/back"
      made=$(sed -n '2s/^# //p' "$work/back")
      old=$("$t3" environment list --json | jq -r --arg url "$address" --arg made "$made" \
        '.[] | select(.linkedAt < $made and (.urls | index($url))) | .environmentId')
      for id in $old; do "$t3" environment unlink "$id" > /dev/null; done
      if link_to < "$work/back"; then
        echo "The saved link was used or refused. t3 environment list shows if one works." > "$work/rest"
        note save "$vault" "$title" "$work/rest" > /dev/null
        echo "$title: $said"
      else
        echo "$title: $said" >&2
      fi
    '';
  };

  # On the Studio: use what the mini and the laptop have saved. Nothing tells the
  # Studio about a new link, so this runs with every share-with-new-macs, and an agent
  # can run it at once. A problem with one Mac does not stop the other.
  linkTravelMac = shell.writeShellApplication {
    name = "link-travel-mac";
    text = ''
      status=0
      for title in ${lib.escapeShellArgs (lib.attrValues t3BackNotes)}; do
        ${useOffer}/bin/use-offered-link "$title" || status=1
      done
      exit "$status"
    '';
  };
in
{
  inherit backups linkTravelMac;

  # On the Studio: save four fresh T3 links and the newest backup.
  share = shell.writeShellApplication {
    name = "share-with-new-macs";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.findutils
      pkgs.jq
    ];
    text = ''
      ${common}
      backups="$HOME/${backups}"
      status=0

      # A new Mac uses two, one for its T3 app and one for its agents. Each works
      # once, and unused ones expire. The address is the public one of T3 Connect,
      # so it works away from home too.
      host=$(jq -er .connectTunnel.hostname "$HOME/.t3/userdata/server-runtime.json") &&
        for _ in 1 2 3 4; do
          "$HOME/.local/bin/t3" auth pairing create --ttl 30d --label "New Mac" \
            --base-url "https://$host/" --json |
            jq -er '"t3code://pair?pairingUrl=" + (.pairUrl | @uri)'
        done > "$work/t3" &&
        # PeerLinks.link in T3 0.1.17 registers its session as "T3 Code · "
        # followed by the sending environment's label. Keep that label after
        # the one-time links so it survives their use and stays out of Nix.
        "$HOME/.local/bin/t3" environment name |
          jq -Rsc '{client: ("T3 Code · " + (rtrimstr("\n") | rtrimstr(" (the machine name)")))}' >> "$work/t3" &&
        note save "$vault" "${t3Note}" "$work/t3" || status=1

      # After the links, because Raycast may still be writing when this starts.
      newest=$(find "$backups" -type f -name '*Z-????????.rayconfig' | sort | tail -n 1) &&
        [[ -s $backups/backup.key ]] && {
        basename "$newest" && echo "$(< "$backups/backup.key")" && base64 "$newest"
      } > "$work/raycast" && note save "$vault" "${raycastNote}" "$work/raycast" || status=1

      ${linkTravelMac}/bin/link-travel-mac || status=1

      exit "$status"
    '';
  };

  # On a Mac that was set up before: give T3 its old identity back before it first starts.
  restoreT3 = shell.writeShellApplication {
    name = "restore-t3-identity";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      ${common}
      ${identity}
      if [[ -e $t3data/environment-id ]]; then exit 0; fi
      saved=$(note list "$identity")
      if [[ -z $saved ]]; then exit 0; fi
      note get "$vault" "$identity" "$work/saved"
      # The T3 from before the reset made the code in this note.
      echo "The travel Mac was reset." > "$work/back"
      note save "$vault" "${t3BackNote}" "$work/back" > /dev/null || true
      mkdir -p "$t3data/secrets"
      while read -r file data; do
        base64 -d <<< "$data" > "$work/file"
        mv "$work/file" "$t3data/$file"
      done < "$work/saved"
    '';
  };

  # On a new Mac: put the backup where Raycast looks for it. Raycast then opens its
  # own restore page at its next start, and one press of Restore finishes it.
  # A Mac that has backups of its own is not new, and nothing here touches it.
  restoreRaycast = shell.writeShellApplication {
    name = "restore-raycast";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      ${common}
      backups="$HOME/${backups}"
      if [[ -e $backups/backup.key ]]; then exit 0; fi
      note get "$vault" "${raycastNote}" "$work/raycast"
      name=$(sed -n 1p "$work/raycast")
      if [[ ! $name =~ ^[0-9]{8}T[0-9]{6}Z-[0-9a-f]{8}[.]rayconfig$ ]]; then
        echo "Unexpected Raycast backup in 1Password." >&2
        exit 1
      fi
      tail -n +3 "$work/raycast" | base64 -d > "$work/$name"
      sed -n 2p "$work/raycast" > "$work/backup.key"
      printf %s "$backups/$name" > "$work/pending-restore"
      mkdir -p "$backups"
      # Raycast acts on pending-restore, so that one comes last.
      mv "$work/$name" "$work/backup.key" "$backups/"
      mv "$work/pending-restore" "$backups/"
    '';
  };

  # On a new Mac: open one link. T3 asks "Add the backend at …?" and keeps the
  # connection after one yes. It writes connection-catalog.json only when it
  # saves a connection, so until then the next login asks again.
  linkT3 = shell.writeShellApplication {
    name = "link-t3";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      ${common}
      app="/Applications/T3 Code (Beta).app"
      if [[ ! -d $app || -e $HOME/.t3/userdata/connection-catalog.json ]]; then exit 0; fi
      ${firstLink}
      ${dropLink}
      /usr/bin/open -a "$app" "$link"
    '';
  };

  # On a new Mac: link its own T3 server to the Studio's, so that its agents can
  # give work to the Studio. Without this, T3 asks for the link in a card. T3 ends
  # a link after 30 days without use, and then the next login makes a new one.
  linkStudio = shell.writeShellApplication {
    name = "link-studio";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      ${common}
      ${linkTo}
      # The app writes both when it starts its server, and a server that is off has
      # no file. The t3 in ~/.local/bin is missing on a Mac where T3 had settings
      # before its first start.
      t3="$HOME/.t3/bin/t3"
      server="$HOME/.t3/userdata/server-runtime.json"
      for _ in {1..60}; do
        if [[ -x $t3 && -e $server ]]; then break; fi
        sleep 1
      done
      if [[ ! -x $t3 || ! -e $server ]]; then exit 0; fi
      ${firstLink}
      # While the Studio is away T3 does not send the code, so that link stays on the list.
      links=$("$t3" environment list --json)
      if jq -e --arg url "$address" 'any(.status != "expired" and (.urls | index($url)))' <<< "$links" > /dev/null; then
        exit 0
      fi
      if link_to < "$work/studio"; then
        ${dropLink}
      fi
      echo "$said"
    '';
  };

  # On a travel Mac: save a link to this Mac for the Studio. T3 gives this Mac an
  # address that the Studio can reach once its owner has signed in to T3 Connect, and
  # writes it to server-runtime.json, which starts this.
  offerLink = shell.writeShellApplication {
    name = "offer-link";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      ${common}
      t3="$HOME/.t3/bin/t3"
      server="$HOME/.t3/userdata/server-runtime.json"
      # launchd can miss a change that comes while this runs (launchd.plist(5)), and T3
      # has the address some time after it first writes this file: a few seconds, or
      # half a minute after a reset.
      address() { host=$(jq -er '.connectTunnel.hostname // empty' "$server" 2> /dev/null); }
      for _ in {1..90}; do
        if address; then break; fi
        sleep 1
      done
      if [[ ! -e $server ]]; then exit 0; fi
      ${keepT3}/bin/keep-t3-identity || true
      # A session from the other travel Mac says nothing about the Studio.
      note get "$vault" "${t3Note}" "$work/t3"
      if "$t3" auth session list --json | jq -e --rawfile links "$work/t3" '
        ($links | split("\n") | map(fromjson?) | .[0].client) as $studio |
        any(.subject == "mcp-client" and $studio != null and .client.label == $studio
          and .expiresAt > (now | todate))' > /dev/null; then
        exit 0
      fi
      saved=$(note list "${t3BackNote}")
      if [[ -n $saved ]]; then
        note get "$vault" "${t3BackNote}" "$work/old"
      fi
      if [[ -z $host ]]; then
        # A saved link works again as soon as T3 has the same address again.
        if grep -qs '^https:' "$work/old"; then exit 0; fi
        # The Studio has no other way to find out why there is no link.
        "$t3" connect status --json |
          jq -r '"No address. T3 Connect there: linked \(.linked), revoked \(.revoked), " +
            "answers \(.reachability.status)"' > "$work/back"
        # That question made T3 check its address, so it may have one now.
        sleep 3
        address || true
      fi
      if [[ -n $host ]]; then
        if grep -qsF "https://$host " "$work/old"; then exit 0; fi
        "$t3" auth pairing create --ttl 30d --label Studio --base-url "https://$host/" --json |
          jq -er '.pairUrl | sub("/pair#token="; " ")' > "$work/back"
        # When it was made, for link-travel-mac. T3 skips such a line.
        date -u '+# %FT%TZ' >> "$work/back"
      fi
      if cmp -s "$work/old" "$work/back"; then exit 0; fi
      note save "$vault" "${t3BackNote}" "$work/back" > /dev/null
    '';
  };

  # On a new Mac, once the setup window is closed: open what its owner has to
  # allow, one after the other. No profile can allow either
  # (../../docs/operations/mdm.md). Tried on a test Mac with macOS 27.3.1, Shottr
  # 1.10.0 and FluidVoice 1.6.15, 2026-12-23.
  askPermissions = shell.writeShellApplication {
    name = "ask-permissions";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      # answered SERVICE APP PROGRAM: until APP's permission changes, which macOS
      # writes to its log, or PROGRAM quits, which was showing the question. After five
      # minutes the next question comes anyway. Sooner, it would come over the one
      # that somebody is still answering.
      answered() {
        local program
        for _ in {1..50}; do
          if program=$(/usr/bin/pgrep -nx "$3"); then break; fi
          sleep 0.2
        done
        /usr/bin/grep -q TCCDEvent < <(
          timeout 300 /usr/bin/log stream --predicate "process == 'tccd' AND
            eventMessage CONTAINS 'service=kTCCService$1,' AND eventMessage CONTAINS 'identifier=$2>'"
        ) &
        timeout 300 /usr/bin/caffeinate -w "$program" &
        wait -n || true
        jobs -p | /usr/bin/xargs kill 2> /dev/null || true
        wait || true
        sleep 1
      }

      # Screen recording for Shottr, in System Settings. Shottr is on that page
      # only after it has asked, which it does when it starts.
      if [[ -d /Applications/Shottr.app ]]; then
        /usr/bin/open -gj /Applications/Shottr.app
        for _ in {1..20}; do
          sleep 1
          # macOS's box, whose only use is a button to the same page.
          if ! /usr/bin/pkill -x universalAccessAuthWarn; then continue; fi
          # While Shottr runs, macOS wants to quit and reopen it after the switch.
          /usr/bin/pkill -x Shottr || true
          /usr/bin/open 'x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture'
          answered ScreenCapture cc.ffitch.shottr 'System Settings'
          /usr/bin/open -gj /Applications/Shottr.app
          break
        done
      fi

      # The microphone for FluidVoice. It is on no page before FluidVoice has asked,
      # and only the button beside Microphone in its window makes it ask. Its page of
      # news would cover that button. ReleaseHighlightsPolicy.swift has this key.
      app=/Applications/FluidVoice.app
      if [[ -d $app ]]; then
        about() { /usr/bin/plutil -extract "$1" raw -o - "$app/Contents/Info.plist"; }
        # The inner quotes keep defaults from reading ( ) as a list.
        /usr/bin/defaults write com.FluidApp.app FluidVoiceSeenReleaseHighlightVersions \
          -array "\"$(about CFBundleShortVersionString) ($(about CFBundleVersion))\""
        /usr/bin/open "$app"
        answered Microphone com.FluidApp.app FluidVoice
      fi
    '';
  };
}
