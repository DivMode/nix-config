# Always-on T3 Code host

How a home Mac that other devices reach through T3 Connect comes back after an
outage, and how its T3 server moved to T3's background service. Checked
against T3 Code 0.1.15 and 0.1.16 on macOS 27.0.1, 2026-12-12 and 13.

## Live state

Since 2026-12-13 01:18 UTC the Mac Studio host runs T3's background service
(`com.t3tools.t3code.service`, `~/.t3/runtime/versions/0.1.16/t3`) on the
same `~/.t3`, and T3 Code runs as a client (`localEnvironmentEnabled: false`).
The automated handoff below did it, and checked the result:
- The service is launchd-managed with `KeepAlive` and `RunAtLoad`.
- The environment ID is unchanged, and the only listener is `127.0.0.1:3773`.
- T3 Connect is reachable, all 8 projects list, and agent shells under the
  service read the checkouts on `/Volumes/Data`.

The reopened app attached through T3 Connect. Within one second of each other,
the app wrote its connection catalog, the server approved a "T3 Code Desktop"
Connect device, and a "T3 Connect" desktop session connected.

## Studio remote desktop

After FileVault unlock, open Screen Sharing on another Mac on the same
network. Connect to the Studio's address as its primary local user and
confirm you can see and control the desktop. Repeat after a restart.

On a newly set up Studio, first turn Screen Sharing off and on once in **System
Settings → General → Sharing**. Activation starts the service, but only that switch
lets it capture the screen and control the mouse. Before it, a viewer signs in and
gets "Screen Sharing is not permitted" (`screensharingd` logged `postEventFlag 0
screenCaptureFlag 0`, and 1 for both afterwards; macOS 27.0.1, 2026-12-24). For the
best picture choose **High Performance** with one virtual display.

At the desk, one keyboard and mouse work on both Macs through Universal Control
(`modules/darwin/universal-control.nix`). Both Macs must be signed in to the same
Apple Account, unlocked and close together. The first time, push the pointer through
the edge of one screen toward the other. **Displays → Arrange** sets the side.

The Studio also installs UniFi Endpoint. [UniFi Remote Desktop](https://community.ui.com/releases/Site-Manager-5-13-1/73b10cd2-65df-41a9-9982-d32e4d3d76ca)
requires separate pairing with a code from **Site Manager → Clients**.
Open **Remote Desktops** there to connect. The client key pairs the Mac.
An invitation for One-Click WiFi or VPN is separate. WiFi is for joining a
nearby network and VPN provides a route back to the home network while away.
In macOS privacy settings, **Screen & System Audio Recording** lets UniFi
Remote Desktop show the screen and **Device Control and Data Access** lets
it control the mouse and keyboard. Verify both from another device before
disconnecting the display.

## Temp files on the Studio

The checkouts, build output and package caches are on the external volume. Temp
files are not, so that a session's own work does not wait when macOS holds back
that volume ([how to end that](volume-watch.md)). `agentScratch` in
[`caches.nix`](../../modules/home/caches.nix) decides:

| | Directory |
| --- | --- |
| T3's server and its own browser | macOS's per-user temp directory and `~/.t3` |
| Claude Code sessions (`CLAUDE_CODE_TMPDIR`) | `~/.agent-scratch` |
| Shells of agents and terminals (`TMPDIR`), so also test browsers' profiles | `~/.agent-scratch` |
| Browsers of Playwright and Puppeteer | `~/Library/Caches/ms-playwright`, `~/.cache/puppeteer` |
| Releases and the compiler cache | `tmp` in the external cache directory |

- A session keeps the directories it started with. One from before this change
  stays on the external volume until T3 starts its agent process again.
- With less than 64 GiB free on the internal volume, a new session's own files go
  to the external one, and `claude` says so. Shells and browsers stay internal, and
  so does everything while [the watch](volume-watch.md) reports trouble.
- To choose by hand, start `claude` with `CLAUDE_CODE_TMPDIR` and `TMPDIR` set to
  the same directory. With only the first, its shells keep the `TMPDIR` of the
  terminal it was started from.
- `prune-caches` clears `~/.agent-scratch` every night: a session with over 1 GB
  once it is idle for a day, everything else after a week. It skips sessions that
  still run, links, and what it cannot read.
- At 15 minutes past each hour on the Studio the same job checks free space
  on the cache volume. Below 256 GiB it clears Cargo build output with no
  file written for a day, skipping open or locked profiles. It leaves checkouts
  and session files alone between nightly runs. See `~/Library/Logs/prune-caches.log`.
- The agent still works in a checkout on the external volume, so its reads of
  the checkout wait during a stall.

Check a new session from one of its shells. Both paths must be internal:

```sh
echo "$CLAUDE_CODE_TMPDIR $TMPDIR"
```

`rebuild.sh` builds the `agent-scratch` check with the system, so a change that
puts either directory back on the external volume is refused before activation.

To undo it, revert the change, take that check out of `rebuild.sh` and rebuild.
That puts `CLAUDE_CODE_TMPDIR` back in `~/.claude/settings.json`, which running
sessions take over at once: from then on they write to the external volume.
`~/.agent-scratch` stays, and nothing clears it any more. Delete it when no
session uses it.

## Travel Mac mini

Start with [Set up a Mac](../setup/abm.md#set-up-a-mac).

The mini keeps its own encrypted tunnel to the home router
(`modules/darwin/home-vpn.nix`, `homeVpn` in `local.nix`), so nothing has to be
switched on when it leaves. It reaches the Studio's screen and its disk unlock at the
Studio's tunnel address even when the server that carries WARP is down.
`sudo wg show` says when the router last answered. No answer for more than three
minutes means that this network drops WireGuard, or that home is offline.

The mini (`travel-mac`) runs agents of its own and uses the Studio's as well. T3
Code's picker chooses the Mac for each thread. Its own server runs inside the app
and stops when T3 Code quits. The Studio is reached at the public address that T3
Connect gives it. If **Local environment** is off in T3's settings, `serve-t3` in
`modules/home/login-apps.nix` turns it on and restarts T3 Code for it, at login or
after a rebuild that changes the login script. Nothing else here restarts the app. An inherited `t3Code.serviceHandoff` has no
effect on the mini.

1. Setup opens T3 Code with a link to the Studio (`modules/home/new-mac.nix`).
   Say yes when it asks to add that backend. A second link lets the mini's agents
   give work to the Studio, and nobody is asked. Neither needs an account. The
   Studio keeps four such links in 1Password, enough for two Macs. They expire
   after 30 days, so the Studio renews them at login and with every weekly Raycast
   backup. If none is left, sign in to T3 Connect with the Studio's account.
   In **Settings → Environments**, check that the Studio is connected.
2. macOS asks once whether T3 Code may find devices on local networks. Click
   **Allow**: agents sign commits through a server on the home network. The question
   comes only with the local environment on, and no profile can answer it
   ([why](mdm.md)). Seen on a test Mac with T3 0.1.17 and macOS 27.3.1, 2026-12-23.
3. Sign in to T3 on its welcome page with the Studio's account, and click **Continue**
   under **Set up T3 Connect**. That gives the mini an address, and `offer-link` then
   saves a link to the mini in 1Password. `link-travel-mac` uses it on the Studio, so
   that the Studio's agents can work on the mini. It runs with the job that renews the
   links above, which can take a week. Any agent on the Studio can run
   `link-travel-mac` to have it at once. Without a link it says what the mini reported.
   If the Studio has lost the link, end its session on the mini in **Settings →
   Sharing & access** and reopen T3 there, so that the mini saves a new one.
   Then sign in to Claude on the same page. Only the mini's own agents need that.
   After a reset the mini is the same one to T3: `keep-t3-identity` saved its ID, key
   and place in the account in 1Password, and `restore-t3-identity` puts them back
   before T3 first starts. So it has its address again without a sign-in, within
   about 80 seconds in a test with T3 0.1.17 on 2026-12-24, and takes no second
   place. A free account has three. A Mac that is gone for good keeps its place until
   someone deregisters it on T3's account page.
4. Leave the Studio logged in. Move the mini off the home LAN, for example
   to a phone hotspot. Reopen T3 Code and verify that the Studio reconnects.
   Open an existing Studio project and run `cat /etc/nix-config/host` in
   a new T3 terminal. The Studio prints `example-mac` and the mini prints
   `travel-mac`. No inbound port, LAN sharing or Tailscale Serve is needed.

## MacBook

Use the same setup steps as the mini. The two Macs share the `travel-mac`
configuration and keep separate T3 identities and pairing links. On the
Studio, `link-travel-mac` checks for both offers. To send work from the
MacBook to the mini, add the mini in T3 Code's **Environments** and choose
it for the thread. Leave the mini logged in with T3 Code running.

The MacBook uses the Studio's T3 Connect address and Cloudflare One. It
doesn't need the mini's WireGuard tunnel. macOS controls sleep on the
MacBook, so start work that should continue with the lid closed on the
mini or the Studio.

## What is declared

Two `local.nix` switches, both off unless a host sets them:

| `local.nix`                        | Module                        | Effect                                                                                                                                                |
| ---------------------------------- | ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `power.startOnPowerConnect = true` | `modules/darwin/power.nix`    | `pmset -c autorestartatconnect 1`, Energy's "Start up when power is connected: Always". The Mac boots whenever AC returns, also after a normal shutdown. |
| `t3Code.startAtLogin = true`       | `modules/home/login-apps.nix` | The `start-login-apps` agent opens T3 Code at every login on either Mac. The Studio's background service starts independently.                        |

`restartAfterFreeze` stays on for every host. `restartAfterPowerFailure` stays
on where `startOnPowerConnect` is off. With it on, the module leaves it
undeclared: setting Always cleared `autorestart` when tried (Mac Studio,
macOS 27.0.1, 2026-12-12), and Always covers power failures anyway.
If `pmset -g cap` lacks `autorestartatconnect`, activation enables
`autorestart` instead. Each host controls its own opt-in. Opting out
disables Always where supported.

## Recovery after an outage

1. AC returns. A UPS whose output never dropped gives the Mac no power edge,
   so nothing happens. This setting is for an outage that outlasts the UPS:
   the Mac shuts down (or loses power), the UPS output turns off, and the
   Mac boots when that output comes back. No UPS-triggered shutdown is
   configured on this host today; a UPS that is chosen later must cut its
   output after the shutdown for this to apply. Apple asks for about 30
   seconds without power before power returns (support.apple.com/125517).
2. The Studio enables Remote Login for [FileVault unlock over SSH](https://support.apple.com/guide/security/sec8447f5049/web).
   At the unlock screen, connect over WARP and enter the login password.
   This still needs a reboot test. After boot, the Studio denies all SSH logins.
3. After macOS user login, the Studio's background service starts and
   `start-login-apps` opens T3 Code. T3 Connect should reconnect with its
   stored authorization. This still needs a reboot test.
4. Check from any device signed in to the same T3 account, or on the host:
   `t3 connect status` should end with "Other devices can reach this
   machine".

Logging out stops T3 Code, whichever way it runs: T3's macOS background
service is also a per-user LaunchAgent that "starts at login, stops at
logout" (upstream `docs/user/background-service.md`). Lock the screen
instead of logging out.

## Desktop server or background service

Why the desktop app owned the server until the switch, and what the switch
trades:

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

## Threads across restarts

Threads, projects and settings live in `~/.t3/userdata` (`statev2.sqlite`),
so every server on this home, the app's or the service's, shows the same
ones. **Settings → Continue threads after restarts**
(`continueThreadsAfterServerUpdate`, default true in 0.1.15, upstream
`apps/server/src/orchestration-v2/RestartContinuation.ts`) continues eligible
threads that a restart cut short. It is best effort: whether a provider
session resumes is up to its runtime (`canResumeAfterRestart`,
`supportsNativeResume`), not checked provider by provider, and it is no
reason to stop a server under active work. On this host
`~/.t3/userdata/settings.json` has no value for it and the machine policy
does not set it, so the default, on, applies (2026-12-12).
`autoResumeLimitedThreads`, turned off by the machine policy
(`modules/darwin/t3code.nix`), is about usage limits, not restarts.

## Worktree storage

On the Studio, T3's **Delete merged worktrees** is on by default. T3 checks
the pull request and branch, pending work, running threads and open T3
terminals. **Any local files** protects edits, untracked files and ignored
files such as `.env`. T3 can still remove `node_modules`. A project can
opt out. This policy adds no time limit and only covers worktrees T3
manages. Manually created Git worktrees still need separate review.

## The `t3` commands on this Mac

- `~/.t3/bin/t3`: written by the desktop app. It runs the app's bundled
  server code (`ELECTRON_RUN_AS_NODE`), so it is always the app's version.
  BareDeck runs this one.
- `~/.local/bin/t3`: a symlink to `~/.t3/bin/t3`, what `t3` on PATH runs.
- `~/.t3/runtime/versions/<version>/t3`: the standalone runtime the
  background service runs. Absent until `t3 service install` (or upstream's
  installer) downloads it.

Nothing in this repository installs a standalone `t3`, and the cutover below
does not need one. `t3 service install` downloads the runtime matching its
own version itself (`ensurePinnedRuntimeInstalled` in the server bundle),
checks it against the release's `SHA256SUMS`, and refuses one that does not
print that version. Run from the app's launcher, that is the app's version
by construction. "Only the standalone t3 can install itself" is `t3
install`'s refusal, not `t3 service install`'s. A copy staged by Nix would
be a second owner of `~/.t3/runtime/versions`, which T3 itself replaces on
`t3 update` and prunes.

Checked 2026-12-12 without touching `~/.t3`: the 0.1.15 darwin-arm64 archive
matched `SHA256SUMS` (`df287940…09d64`), printed `t3 v0.1.15` with a
throwaway `T3CODE_HOME`, and is signed by the same team (`ARK85ZXQ4Z`) as
the app.

## Cutover to the background service

### Automated handoff

`t3Code.serviceHandoff = { id = "…"; maxWaitHours = 48; }` in `local.nix`
declares the `t3-service-handoff` launchd agent
(`modules/home/t3-service-handoff.nix`, Rust source beside it). It runs once,
from launchd, outside T3's process tree:

1. **Waiting.** Every minute it lists every project's threads through
   `~/.t3/bin/t3 thread list`. A thread is quiet only when its status is a
   settled one (idle, completed, interrupted, failed, cancelled,
   rolled_back) and it has no pending background tasks and no thread wait.
   Live statuses (queued, preparing, starting, running, waiting), an unknown
   or missing status, and a project whose list cannot be read all count as
   busy.
2. After three quiet checks in a row and one more check right before, it asks
   T3 Code to quit once with `NSRunningApplication.terminate`, the standard
   quit request (no signal, no UI scripting). If the app declines, nothing
   has changed, and the agent waits: quitting T3 Code once by hand, or
   switching off **Local environment**, starts the switch.
3. **Switching.** With the app quit and the home free, it copies
   `~/.t3/userdata/desktop-settings.json` to its state directory, writes
   `localEnvironmentEnabled: false` atomically, and runs
   `~/.t3/bin/t3 service install`. A settings file it cannot read as a JSON
   object is left alone: it reopens T3 Code and ends **blocked**.
4. It checks the service for up to 5 minutes: `serviceManaged: true` in
   `server-runtime.json`, the environment ID recorded at arming, launchd job
   `gui/<uid>/com.t3tools.t3code.service` running with `KeepAlive` true and
   the server in its process tree, `lsof` showing that tree listening on the
   server's port and only on loopback (no answer from `lsof` fails the
   check), no other listener on that port, `t3 connect status` reachable, and
   every project's threads listed through the service. Then it opens
   T3 Code, which starts as a client, and after 30 seconds checks again for
   up to 2 minutes.
5. **Completed** when those pass. Every 30 seconds for 15 minutes more it
   looks for the desktop attaching: a desktop session whose last connect is
   after it opened (its `connected` flag reads false even for the hosting
   desktop, and a saved-environment record alone can be stale). The result
   is recorded, not acted on: a desktop that has not attached yet is a client to connect
   in its Connections settings, not a reason to undo the service.

Any failure after a change rolls back: `t3 service uninstall`, then the
plist and the launchd job must be gone; quit the client app (if it does not
quit, it waits up to 24 hours for a manual quit or for Local environment
to be switched back on, and otherwise resumes at its next start, such as a
login), remove
`localEnvironmentEnabled`, open T3 Code, and wait for it to host the same
environment ID again (**rolled_back**, or **rollback_failed** with the
reason). If nothing is quiet within
`maxWaitHours`, it ends **expired** with nothing changed. Once it has ended
it is inert, including at later logins; remove `serviceHandoff` from
`local.nix` afterwards. A new `id` arms it again.

Status, with no tokens in either:

- `~/Library/Logs/t3-service-handoff.log`, one line per step.
- `~/Library/Application Support/t3-service-handoff/<id>/state.json`: the
  phase, detail, check results and attachment note, plus the settings backup
  beside it.
- `t3-service-handoff-check` prints the read-only preflight and the busy
  threads now.

#### What the 2026-12-13 run did

The owner waived the quiet window. The quit, NSRunningApplication's normal
request, was honoured both times.

**First attempt (rolled back).** At 01:14 UTC `t3 service install` failed in
three seconds with "Background setup failed while downloading the t3 release
archive". The helper's log keeps only the first 400 characters, so the HTTP
status and host it failed on are not known. The same archive downloaded with
`curl` a minute later. The rollback restored the desktop host in five seconds.

**Second attempt (completed).** The 0.1.16 runtime was staged by hand the way
T3's installer lays it out:
- The official darwin-arm64 archive matched `SHA256SUMS`, is signed by team
  `ARK85ZXQ4Z`, and printed `t3 v0.1.16` in a throwaway home.
- It was extracted to `~/.t3/runtime/versions/0.1.16` with a
  `.install-complete` sentinel. With that in place, `ensurePinnedRuntimeInstalled`
  skips the network and only runs `--version` (upstream
  `apps/server/src/cloud/pinnedRuntime.ts`, v0.1.16).

A Nix-built copy of the merged helper then ran from a separate Ghostty window,
with a new state directory, `~/.local/state/t3-service-handoff/2026-12-13-retry`.
It finished at 01:19 UTC. The launchd agent's own run ended `rolled_back` and is
inert.

### By hand

No part of this can run without stopping the server that holds `~/.t3`, so
it stops every running agent turn, including the session that runs it from
inside T3. There is no hand-off to a second server on the same home. Do it
at a quiet moment, by hand. The T3 home stays the same, so the environment
ID, threads, projects, settings, provider logins and the T3 Connect link
carry over.

Do not install the service ahead of time beside the app's local server. It
does not fight for the home: its server exits with code 78 when another one
holds `server-owner.sqlite`, and the service launcher logs "Another T3 Code
server owns this T3 home. This service starts again once it stops." It then
checks every 30 seconds, and starts once the home has been free for two
checks in a row (`serviceLauncher` in the server bundle, 0.1.15). An app
relaunching after an update usually takes the home back first, but at the
next login the service starts at once (`RunAtLoad`) and can get there
before `start-login-apps` opens the app. At other times it takes over
within a minute of the app quitting and staying quit. Then the service holds
`~/.t3`, and the app, Local environment still on, refuses to start with
"This T3 home is unavailable".

1. Record the baseline, anywhere:

   ```sh
   cat ~/.t3/userdata/environment-id
   ~/.t3/bin/t3 --version                 # the version the service will run
   ~/.t3/bin/t3 status --json
   ~/.t3/bin/t3 connect status
   ~/.t3/bin/t3 thread list --project "$PWD" --json | jq length   # in each checkout
   ```

2. Wait until no thread is working. In T3 Code, open **Settings →
   Environments** and switch off **Local environment**. The app relaunches
   with no local server and releases `~/.t3`. Every T3 terminal and agent
   shell ends here, so the rest runs in Ghostty or Terminal.
3. In Ghostty or Terminal, start the service on the same home and check it:

   ```sh
   ~/.t3/bin/t3 service install           # downloads and verifies the matching runtime, then starts it
   ~/.t3/bin/t3 service status
   ~/.t3/bin/t3 status --json             # service.installed true, connect.enabled true
   ~/.t3/bin/t3 connect status            # "Other devices can reach this machine"
   cat ~/.t3/userdata/environment-id      # same as step 1
   jq .serviceManaged ~/.t3/userdata/server-runtime.json   # true, once service status says it runs
   ```

   A first install also writes `T3CODE_LAN=false` to `~/.t3/service.env` and
   suggests `t3 up`. That matches today's settings (no LAN access, T3
   Connect on); `t3 up` is not needed.

   Check that agents can still read the checkouts. Under the service they
   run as `~/.t3/runtime/versions/<version>/t3` started by launchd, not as
   T3 Code.app, so macOS privacy approvals for the app do not carry over,
   and the checkouts are on `/Volumes/Data`. In a T3 terminal or an agent
   turn, list a project there. If macOS refuses, grant Full Disk Access by
   hand in System Settings to the `t3` path in
   `~/Library/LaunchAgents/com.t3tools.t3code.service.plist`, as upstream's
   background-service page says. That path changes with each `t3 update`, so
   the grant may have to be repeated (not tested). Never automate that
   approval.

   Run these outside T3 from now on: on macOS, `t3 service install`,
   `t3 service restart` and a restarting `t3 update` started from inside a
   service-run T3 can stop their own caller before the service starts again
   (pingdotgg/t3code#28552, open).

4. In the desktop app, the host appears as a T3 Connect environment (same
   account); otherwise pair it with `~/.t3/bin/t3 pair`. Check the thread
   counts from step 1.
5. `t3Code.startAtLogin` can stay true in `local.nix`: the app then opens at
   login as a remote-only client, and the service starts itself at login.

Afterwards the app's updates no longer move the server. Update the service
with `t3 update` from outside T3. `~/.t3/bin/t3`, which BareDeck and `t3` on
PATH run, keeps following the app, so its version can differ from the
server's; whether that matters for any command was not tested.

### Rollback by hand

In Ghostty or Terminal:

```sh
~/.t3/bin/t3 service uninstall           # stops it and removes the LaunchAgent; keeps ~/.t3/userdata
```

Then switch **Local environment** back on in T3 Code. It relaunches and
starts its own server on `~/.t3`. Repeat the checks from step 1.
