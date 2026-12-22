{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  inherit (lib)
    concatMapStringsSep
    escapeShellArg
    hasPrefix
    mkIf
    ;

  # A machine whose local.nix predates this module still evaluates.
  shares =
    local.networkShares or {
      server = "";
      account = "";
      mounts = [ ];
      passwordReference = null;
    };

  enabled = shares.mounts or [ ] != [ ];

  passwordReference = shares.passwordReference or null;

  # NetFS rather than `mount_smbfs`, and the reason is a permission boundary,
  # not a preference. /Volumes is root:wheel drwxr-xr-x, so a user agent cannot
  # create a mountpoint there, and mount_smbfs will not create one for you.
  # NetFS creates the mountpoint as root on the user's behalf.
  #
  # Called directly rather than through AppleScript's `mount volume`, because
  # only the direct call can say NoUI. `mount volume` drew three kinds of box:
  # "There was a problem connecting to the server" (2026-08-27), and on a new
  # Mac "You are attempting to connect to the server", then "NetAuthAgent wants
  # to access key" (2026-12-22). Other processes draw them, so redirecting this
  # command's output never hid them. NoUI (NetFS.h, kNAUIOptionNoUI) turns off
  # the first two and the password question, but not the last one, which is the
  # Keychain's own. Only passing the password keeps NetFS out of the Keychain.
  #
  # usage: osascript -l JavaScript mount-share.js URL ACCOUNT < PASSWORD
  # Prints NetFS's result, 0 when the share is mounted. Without a password NetFS
  # looks in the login Keychain. The URL is an argument, never part of the
  # source, so a share name can never be parsed as code.
  mountShare = pkgs.writeText "mount-share.js" ''
    ObjC.import("Foundation");
    ObjC.bindFunction("NetFSMountURLSync", ["int", ["id", "id", "id", "id", "id", "id", "void *"]]);

    function run([url, account]) {
      $.NSBundle.bundleWithPath("/System/Library/Frameworks/NetFS.framework").load;
      const input = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
      const password = $.NSString.alloc.initWithDataEncoding(input, $.NSUTF8StringEncoding);
      const given = password.length > 0;
      const options = $.NSMutableDictionary.alloc.init;
      options.setObjectForKey($("NoUI"), $("UIOption"));
      return $.NetFSMountURLSync(
        $.NSURL.URLWithString($(url)), $(), given ? $(account) : $(), given ? password : $(), options, $(), null);
    }
  '';

  mountScript = shell.writeShellApplication {
    name = "mount-network-shares";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      server=${escapeShellArg (shares.server or "")}
      account=${escapeShellArg (shares.account or "")}

      # Is this server on the network the Mac is attached to RIGHT NOW?
      #
      # Asked before anything touches NetFS, so that a pass away from home costs
      # only a few short probes and never waits for NetFS to give up.
      #
      # Being off the home network is a NORMAL state for this Mac, not a
      # fault. So the answer here decides between doing nothing quietly and
      # mounting — it is not an error path.
      serverPresent() {
        probe=''${server%.}

        case "$probe" in
          *._smb._tcp.local)
            # A Bonjour service instance name is not a hostname — getaddrinfo
            # cannot resolve it, so only DNS-SD can answer, which is also why
            # `nc` is no use in this branch.
            #
            # `dns-sd` never exits on its own: `timeout` is what ends it, so
            # its exit status is always 124 and says nothing. The OUTPUT is
            # the signal. Captured into a variable rather than piped into
            # `grep -q`, because grep closes the pipe on its first match and
            # `set -o pipefail` would then report the SUCCESSFUL case as a
            # failure.
            #
            # Verified 2026-08-27 by advertising an instance locally with
            # `dns-sd -R`: present prints "can be reached at <host>.local.:<port>"
            # within milliseconds, absent prints nothing at all.
            resolved=$(timeout 3 /usr/bin/dns-sd -L "''${probe%._smb._tcp.local}" _smb._tcp local 2>/dev/null || true)
            case "$resolved" in
              *"can be reached at"*) return 0 ;;
              *) return 1 ;;
            esac
            ;;
          *)
            # A plain hostname or address: ask the SMB port itself. -z sends
            # nothing, -G bounds the connect so an unroutable address cannot
            # hold this agent open for the whole TCP timeout.
            /usr/bin/nc -z -G 2 -w 2 "$server" 445 >/dev/null 2>&1
            ;;
        esac
      }

      # Reconcile one share. Idempotent: this runs at login AND on a timer, so
      # doing nothing when the share is already there is the common path.
      reconcile() {
        share="$1"

        # Test the SOURCE, not the mountpoint.
        #
        # If /Volumes/<share> is occupied by anything — a leftover directory, or
        # the share already mounted — macOS quietly mounts the next attempt at
        # /Volumes/<share>-1 instead of failing. A mountpoint-only check would
        # therefore read "not mounted" forever and stack up -1, -2, -3 copies on
        # every timer tick. The remote source is unique; the local path is not.
        if /sbin/mount | /usr/bin/grep -qF "@''${server}/''${share} on "; then
          return 0
        fi

        # ONE attempt, deliberately. By the time execution reaches this line the
        # server has answered, so a failure means something a retry cannot fix.
        # This is a reconciler; the 300s timer is the retry.
        #
        # The ACCOUNT is in the URL deliberately. It matches the form the
        # existing mounts already have, //<account>@<server>/<share>, and
        # without a password it is half the key of the Keychain lookup.
        password=
        ${lib.optionalString (passwordReference != null) ''
          # Never fall back to the Keychain here. NetAuthSysAgent may not use an
          # item that `security` saved, even one that lists it, and macOS then
          # asks for the login password (securityd, 2026-12-22: "ACL partition
          # mismatch: client apple: ACL ( "apple-tool:" )").
          password=$(timeout 20 ${pkgs.python3}/bin/python3 -I ${../../scripts}/onepassword-connect-read.py \
            ${escapeShellArg connectEnv} ${escapeShellArg passwordReference}) || return 1
          [ -n "$password" ] || return 1
        ''}
        result=$(printf %s "$password" | timeout 60 /usr/bin/osascript -l JavaScript ${mountShare} \
          "smb://''${account}@''${server}/''${share}" "$account" 2>&1) || true
        # 17 is EEXIST: the share is already mounted under another server name.
        if [ "$result" = 0 ] || [ "$result" = 17 ]; then
          return 0
        fi

        printf 'could not mount smb://%s/%s: %s\n' "$server" "$share" "''${result:-no answer}" >&2
        return 1
      }

      # At login this agent can start before Wi-Fi has associated, so give the
      # server a short window to appear before concluding it is absent — the
      # same 5 x 10s the per-share retry used to spend, now spent once, and
      # spent on a probe that draws no UI.
      attempt=0
      until serverPresent; do
        attempt=$((attempt + 1))
        if [ "$attempt" -ge 5 ]; then
          # Silent on purpose, and exit 0 rather than 1. This agent runs every
          # 300s forever, so logging every off-site pass would grow an
          # unbounded log describing a machine that is working correctly.
          exit 0
        fi
        sleep 10
      done

      status=0
      ${concatMapStringsSep "\n      " (share: "reconcile ${escapeShellArg share} || status=1") (
        shares.mounts or [ ]
      )}

      # The Dock stack can be one of these shares (local.downloadsDirectory).
      # A remounted share is a new volume, and the bookmark the Dock stored for
      # the old one stops resolving: the stack shows a question mark even
      # though the share is mounted again, and restarting the Dock alone does
      # not clear it (2026-10-21, after the file server rebooted). dock.py
      # --refresh-stale drops only bookmarks that no longer resolve, and
      # restarts the Dock only then, so running it every pass is a no-op
      # whenever nothing went stale. Resolving a bookmark can touch the share,
      # and a server that answers on 445 while the share itself hangs would
      # otherwise hold this pass open; timeout bounds it so the next 300s pass
      # starts clean (launchd never runs two at once, so nothing piles up).
      timeout 20 ${pkgs.python3}/bin/python3 -I ${../darwin/dock.py} --refresh-stale || status=1
      exit "$status"
    '';
  };

  connectEnv = config.nixConfig.secrets.onePassword.connect.envPath;
  setupBootstrap = config.nixConfig.secrets.onePassword.setupBootstrap;
in
{
  config = mkIf enabled {
    assertions = [
      {
        assertion = (shares.server or "") != "" && (shares.account or "") != "";
        message = "local.networkShares needs both `server` and `account` when `mounts` is non-empty. Without the account every mount fails.";
      }
      {
        assertion = passwordReference == null || hasPrefix "op://" passwordReference;
        message = "local.networkShares.passwordReference must be an op:// URI, never the password itself. A literal value here would be copied into the world-readable Nix store.";
      }
    ];

    # RunAtLoad covers login. StartInterval makes it a reconciler rather than a
    # one-shot, which matters because an SMB mount does not survive the server
    # rebooting, the Mac sleeping, or Wi-Fi dropping — and a stale unmount is
    # silent. Chrome would just start writing downloads into a local directory
    # nobody looks in.
    launchd.agents.mount-network-shares = {
      # Off in the setup wizard's install-only generation, which can run before
      # Connect is set up.
      enable = !setupBootstrap;
      config = {
        ProgramArguments = [ "${mountScript}/bin/mount-network-shares" ];
        RunAtLoad = true;
        StartInterval = 300;
        ProcessType = "Background";
        StandardErrorPath = "${local.homeDirectory}/Library/Logs/mount-network-shares.log";
      };
    };
  };
}
