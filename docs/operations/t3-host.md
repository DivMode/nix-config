# Always-on T3 Code host

How a home Mac that other devices reach through T3 Connect comes back after an
outage, and how to move its T3 server to T3's background service if that is
ever wanted. Checked against T3 Code 0.1.15 on macOS 27.0.1, 2026-12-12.

## What is declared

Two `local.nix` switches, both off unless a host sets them:

| `local.nix`                        | Module                        | Effect                                                                                                                                                |
| ---------------------------------- | ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `power.startOnPowerConnect = true` | `modules/darwin/power.nix`    | `pmset -c autorestartatconnect 1`, Energy's "Start up when power is connected: Always". The Mac boots whenever AC returns, also after a normal shutdown. |
| `t3Code.startAtLogin = true`       | `modules/home/login-apps.nix` | The `start-login-apps` agent opens T3 Code at every login. The app starts the server for `~/.t3`, and T3 Connect with it.                              |

`restartAfterFreeze` stays on for every host. `restartAfterPowerFailure` stays
on where `startOnPowerConnect` is off. With it on, the module leaves it
undeclared: setting Always cleared `autorestart` when tried (Mac Studio,
macOS 27.0.1, 2026-12-12), and Always covers power failures anyway. A Mac
that travels keeps both switches off: activation then enforces
`autorestartatconnect 0` wherever pmset supports it.

## Recovery after an outage

1. AC returns. A UPS whose output never dropped gives the Mac no power edge,
   so nothing happens. This setting is for an outage that outlasts the UPS:
   the Mac shuts down (or loses power), the UPS output turns off, and the
   Mac boots when that output comes back. No UPS-triggered shutdown is
   configured on this host today; a UPS that is chosen later must cut its
   output after the shutdown for this to apply. Apple asks for about 30
   seconds without power before power returns (support.apple.com/125517).
2. The Mac boots to the FileVault unlock screen. **Someone must type the
   password at the Mac**: FileVault stays on, Remote Login (SSH) is off by
   the owner's choice, so macOS's SSH FileVault unlock is not available.
3. After that login, `start-login-apps` opens T3 Code. T3 Connect is
   expected to reconnect by itself with its stored authorization, as it is
   connected now under the app's server; not yet observed after a reboot.
4. Check from any device signed in to the same T3 account, or on the host:
   `t3 connect status` should end with "Other devices can reach this
   machine".

Logging out stops T3 Code, whichever way it runs: T3's macOS background
service is also a per-user LaunchAgent that "starts at login, stops at
logout" (upstream `docs/user/background-service.md`). Lock the screen
instead of logging out.

## Why the desktop app owns the server

- One server per T3 home. A server holds `~/.t3/userdata/server-owner.sqlite`
  for its lifetime. When the background service holds it, the desktop app
  shows "This T3 home is unavailable" and quits
  (`startLocalBackend` in the app's `apps/desktop/dist-electron/main.cjs`).
- On macOS the desktop server keeps running with no window open: its
  `window-all-closed` handler quits only when `platform !== "darwin"`, and a
  window's `closed` handler only forgets the window (same file, 0.1.15).
  Upstream's remote-access page says closing the last window stops the
  server; the 0.1.15 macOS source does not. Not tested at run time, because
  closing the window would interrupt live work. Quitting the app (⌘Q) does
  stop it.
- The service lifetime on macOS is the same login session, so switching buys
  only a restart if the server process itself dies (`KeepAlive`), at the cost
  of a second update path (`t3 update`, outside the cask) and a
  remote-only desktop app.

## Cutover to the background service (prepared, not live)

Do this only at a quiet moment: it stops every running agent turn on the
host. The T3 home, `~/.t3`, stays the same, so the environment ID, threads,
projects, settings, provider logins and the T3 Connect link carry over.

Run every `t3` command below from a terminal outside T3 Code (Terminal or
Ghostty, not a T3 terminal or an agent's shell). On macOS, `t3 service
install`, `t3 service restart` and a restarting `t3 update` started inside
T3 can stop their own caller before the service starts
(pingdotgg/t3code#28552, open).

1. Record the baseline:

   ```sh
   cat ~/.t3/userdata/environment-id
   t3 status --json
   t3 connect status
   t3 thread list --project "$PWD" --json | jq length   # per project, run in each checkout
   ```

2. Install the standalone CLI at the desktop app's version. Before doing
   this for real, declare that install in this repository the way the
   self-updating `claude` and `agy` launchers are
   (`modules/home/development.nix`, `modules/home/ai/default.nix`) instead
   of running the installer by hand (the desktop
   launcher at `~/.t3/bin/t3` cannot install a service: "Only the standalone
   t3 can install itself"):

   What the declaration must reproduce, not a command to paste: upstream's
   installer, `curl -fsSL https://t3.codes/install.sh` run with
   `T3CODE_VERSION=0.1.15`, then `~/.local/bin/t3 --version` reading
   0.1.15.

3. Wait until no thread is working. In T3 Code, open **Settings →
   Environments** and switch off **Local environment**. The app relaunches
   with no local server and releases `~/.t3`.
4. Start the service on the same home and check it:

   ```sh
   ~/.local/bin/t3 service install
   ~/.local/bin/t3 service status
   ~/.local/bin/t3 status --json          # connect.enabled: true
   ~/.local/bin/t3 connect status         # "Other devices can reach this machine"
   cat ~/.t3/userdata/environment-id      # same as step 1
   ```

5. In the desktop app the host now appears as a T3 Connect environment (same
   account), or pair it locally with `t3 pair`. Check that the threads from
   step 1 are there.
6. In `local.nix`, `t3Code.startAtLogin` may stay true: the app then opens
   as a remote-only client. Rebuild.

### Rollback

From a terminal outside T3:

```sh
~/.local/bin/t3 service uninstall        # stops it and removes the LaunchAgent; keeps ~/.t3/userdata
```

Then switch **Local environment** back on in T3 Code (it relaunches and
starts its own server on `~/.t3`), and repeat the checks from step 1. `t3 uninstall`
also removes the standalone CLI and keeps `~/.t3/userdata`.
