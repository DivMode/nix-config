# When the external drive stops answering

On the Studio, macOS can stop opening files on the external drive while the Mac
itself is online and healthy. In the cases seen so far a macOS permission question
was waiting on its screen, and files opened again after somebody answered.
`volume-watch` ([module](../../modules/darwin/volume-watch.nix)) checks once a minute
and shows a dialog after 45 seconds of trouble. It never answers a question, restarts
anything or writes to the drive.

## See what is wrong

Connect to the Studio's screen. Both ways are set up in
[Studio remote desktop](t3-host.md#studio-remote-desktop).

1. **UniFi Remote Desktop**, also from an iPad. It runs from the internal disk and
   kept working through the outage of 2026-12-26.
2. **Screen Sharing**, if the first does not connect. It needs the home network or a
   VPN into it. Nobody has tried it from outside the home yet.

SSH does not help: after the disk is unlocked, the Studio refuses every SSH login.

Then read the status. Neither of these starts a login shell or reads the external
drive.

- **Finder:** click the desktop, choose **Go → Home**, open **Applications**
  there and double-click **Drive Status**. **Refresh** reads the status again.
- **Terminal:** open it from **Go → Utilities**. Its first window may hang,
  because it starts the normal shell. Leave it. Choose **Shell → New Command…**,
  leave **Run command inside a shell** off, and enter:

  ```sh
  /run/current-system/sw/bin/volume-watch status
  ```

For a shell to work in, enter this in the same **New Command…** window. It reads
no startup files, so give programs by their full path, such as `/usr/bin/log`, and
stay out of folders on the drive.

```sh
/bin/bash --noprofile --norc
```

## End it

1. Look for the permission question, also behind other windows and on other
   Spaces.
2. Read which app asks, and for what. Choose **Allow** only if you expect that app
   to need that access. Choose **Don't Allow** for anything you do not recognise.
   Review each question by itself.
3. Look again. A second question can be behind the first.
4. Wait. On 2026-12-26 the programs needed 16 minutes after the last answer to catch
   up. The watch closes its dialog and says when a file opens again.
5. If no question is on the screen, or files still do not open half an hour after the
   last answer, the cause is something else. Give an agent on another Mac the text of
   the status.

Leave the drive plugged in. Restarting T3 Code or the Mac ends the agents' work, so
keep that for when the steps above did not help.

## What the status means

| Exit code | Meaning |
| --- | --- |
| 0 | A file on the drive opened within the last three minutes. |
| 1 | Trouble. The text says which kind, since when, and what to do. |
| 2 | The watch itself has not reported for three minutes, or never has. |

- **Gets no answer:** either macOS has not said whether the check may open the file,
  or opening it does not finish. The file on the internal disk opened.
- **Was not allowed to read the drive:** macOS said no to `nix-agent-launcher`. The
  watch looks that up first and then opens nothing, so it never raises the question
  itself. This says nothing about other programs. Find out why before you change a
  permission.
- **Cannot check the drive:** the lookup itself is not available, so the watch opened
  nothing. That is a fault of the watch, not of the drive or a permission.
- **Is not there**, **gives errors:** the drive is not mounted, its marker file is
  gone, or reading failed.
- **This Mac is slow to open any file:** the internal disk's file did not open in
  time either.

For exit code 2 the text ends with a `launchctl kickstart` command. It starts one
check and does nothing if one is running.

A check that hangs is left waiting for up to ten minutes and no second one starts
beside it, because macOS still works through the requests of programs that are
gone. New trouble within 15 minutes of the last alert is not announced until those
have passed. An alert that cannot be shown is logged and tried again at the same
pace, three times at most. The log, with one line for each change, is
`~/Library/Logs/volume-watch.log`.

The watch opens a file and reads 72 bytes. It does not notice a drive that is only
slow, or one whose cached files still open while the rest does not.

It also misses a stall of the login session's permission service if
`nix-agent-launcher` has Full Disk Access: macOS asks the system's service about that
one first, and it kept answering while a dialog held up the other on 2026-12-22. The
MDM profile grants it, and the Studio is not enrolled (checked 2026-12-26). Before
you enroll it, give the watch a launcher without that grant.
