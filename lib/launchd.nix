# How a launchd job starts a program from the Nix store.
#
# At boot launchd can load a job before the Nix volume is mounted. A job whose
# program is a /nix/store path then fails with "Missing executable detected"
# and is marked inactive: launchd never tries it again until it is reloaded.
# On 2026-12-05 that left membrake, the fseventsd guard and its evidence job,
# and the Chrome policy installer down from boot until someone noticed. So a
# job starts /bin/sh, which is on the system volume, and the shell starts the
# program; modules/darwin/launchd-store.nix refuses a job that doesn't.
{
  # For a KeepAlive daemon: wait for the store, then become the program. exec
  # keeps one process, so launchd's SIGTERM and ExitTimeOut reach it.
  waitForStore =
    arguments:
    [
      "/bin/sh"
      "-c"
      ''/bin/wait4path /nix/store && exec "$0" "$@"''
    ]
    ++ arguments;

  # For a StartInterval job, which must never block: when the program isn't
  # there yet, exit at once and let the next interval run it.
  ifStoreMounted =
    arguments:
    [
      "/bin/sh"
      "-c"
      ''[ -x "$0" ] || { echo "the Nix store is not mounted yet; the next interval runs $0" >&2; exit 0; }; exec "$0" "$@"''
    ]
    ++ arguments;
}
