# Counts launchd's Mach ports, and ends the Login Items pane of System Settings
# when there are far too many.
#
# On 2026-12-30 at 14:21:02 launchd logged "message reception failed" with
# 0x1000600c: its table of ports was full, at 305,834 (xnu's config/MASTER,
# CONFIG_IPC_TABLE_ENTRIES_SIZE_MAX). It could start nothing after that, and the
# kernel panicked at 14:24:45. The pane had been open since 2026-12-28.
#
# The pane watched 54 launchd jobs. From its log lines and launchd's ports:
# - Whenever the list of background items changes, which the start or end of a
#   short job can cause, the pane adds a new set of watchers. When two changes
#   overlap, one set stays for good: from 02:05 to 14:20 each job gained 1,318
#   watchers, against 1,374 overlaps.
# - A watcher is two ports in launchd: 86 of 86 on backgroundtaskmanagementd,
#   which uses the same kind.
# - The jobs that show a number had 2,802 watchers each at the end. For all 54
#   that makes 302,616 ports, and launchd has 5,000 without the pane. The last
#   set was added 0.1 s before the error.
# Not known: nobody counted launchd's ports before the crash, or has tried
# whether ending the pane frees them. guard.log will say.
#
# Every ten minutes is enough, and so is a job that launchd has to start: the
# pane took 28,000 ports in its fastest hour, so there are nine hours from the
# limit to a full table. Once it is full, a process that was already running
# could not show a dialog either.
{ local, pkgs, ... }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  launchd = import ../../lib/launchd.nix;
  directory = "/var/db/launchd-ports-guard";

  guard = shell.writeShellScript "launchd-ports-guard" ''
    set -uo pipefail
    PATH=/usr/bin:/bin:/usr/sbin:/sbin
    limit=50000
    pane=/System/Library/ExtensionKit/Extensions/LoginItems.appex/Contents/MacOS/LoginItems
    user=${local.user}
    mkdir -p ${directory} && cd ${directory} || exit 1

    say() { echo "$(date '+%F %T') $*" >> guard.log; }
    count() {
      ports=$(lsmp -p 1 2>/dev/null | awk '$1 == "total" { print $3 }')
      [[ $ports =~ ^[0-9]+$ ]] || { say "could not count launchd's ports"; exit 1; }
    }

    count
    say "ports=$ports"
    if ((ports < limit)); then
      # The next time is a new episode, but not for a count that hovers.
      if ((ports < limit * 4 / 5)); then rm -f episode; fi
      exit 0
    fi

    if [[ ! -e episode ]]; then
      { ps -axo pid,etime,rss,comm; lsmp -p 1; } 2>/dev/null | gzip > "ports-$(date +%Y%m%d-%H%M%S).txt.gz"
      # shellcheck disable=SC2012 # The names are the ones above.
      ls -t ports-*.txt.gz | tail -n +6 | xargs rm -f
    fi

    # ps shows the name a process gave itself, lsof the file it runs.
    for pid in $(ps -axo pid=,comm= | awk -v pane="$pane" '{ pid = $1; sub(/^ *[0-9]+ +/, "") } $0 == pane { print pid }'); do
      lsof -a -p "$pid" -d txt -Fn 2>/dev/null | grep -xF "n$pane" > /dev/null || continue
      before=$ports
      # Its switches take effect when they are clicked: nothing is left to save.
      kill -KILL "$pid"
      sleep 10
      count
      say "ended the Login Items pane, pid $pid: ports $before -> $ports"
    done

    # Ending the pane was enough. The next time is a new episode.
    if ((ports < limit)); then
      rm -f episode
      exit 0
    fi

    # The owner hears of it only if the count still rises after that: first by
    # 1,000 (it varies by 40), then at each half more, five times at most.
    if [[ ! -e episode ]]; then
      echo $((ports + 1000)) > episode
      exit 0
    fi
    # A crash can leave the file empty.
    mark=$(cat episode)
    [[ $mark =~ ^[1-9][0-9]*$ ]] || mark=0
    ((ports > mark)) || exit 0
    # Only some ports show which program they lead to. The pane's do, every
    # second one. A small number says nothing: runningboardd always has 360.
    most=$(lsmp -p 1 2>/dev/null | sed -nE 's/^0x.* \([0-9]+\) (.+)$/\1/p' | grep -vxF launchd | sort | uniq -c | sort -rn |
      awk 'NR == 1 && $1 > 10000 { $1 = ""; print substr($0, 2) }')
    # A dialog needs the owner's session. Until there is one, the mark stays and
    # each check tries again.
    if [[ $(stat -f %Su /dev/console) != "$user" ]]; then
      say "still rising, but $user is not logged in: ports=$ports most=$most"
      exit 0
    fi
    say "still rising, telling $user: ports=$ports most=$most"
    echo $((ports * 3 / 2)) > episode
    launchctl asuser "$(id -u "$user")" sudo -n --user="$user" /usr/bin/osascript -e 'on run argv' \
      -e 'display dialog (item 1 of argv) with title (item 2 of argv) buttons {"OK"} default button "OK" with icon caution' \
      -e 'end run' \
      "On $(date '+%b %e at %H:%M') launchd, the part of macOS that starts every program, held $ports of its 305,834 connections. Normal is 5,000, and the number still rises. When none are left, this Mac freezes and restarts by itself.

    ''${most:+Most of them lead to $most. Quit that program if you know it. }If this message comes back, ask an agent to read ${directory}. Restarting this Mac at a quiet moment also clears it." \
      "This Mac is on its way to a crash" > /dev/null 2>> guard.log &
  '';
in
{
  launchd.daemons.launchd-ports-guard.serviceConfig = {
    # KILL, for the whole group: TERM would end the shell, and with it timeout,
    # but not a command that ignores it, and the next check would run beside it.
    ProgramArguments = launchd.ifStoreMounted [
      "${pkgs.coreutils}/bin/timeout"
      "-s"
      "KILL"
      "300"
      "${guard}"
    ];
    StartInterval = 600;
    RunAtLoad = true;
    ProcessType = "Background";
    # The dialog stays after the check that opened it.
    AbandonProcessGroup = true;
  };

  environment.etc."newsyslog.d/launchd-ports-guard.conf".text = ''
    ${directory}/guard.log  root:wheel  644  3  1024  *  N
  '';
}
