# Set up a Mac

Apple Business sends the travel Mac its settings and installers. The list
that tells Apple what to send is called a **Blueprint**. Use **nix-config
travel-mac** and select the Mac itself. Leave **People** empty. Your normal
Mac login still works. Selecting **All Users** could send the travel setup
to another Mac, including the Studio.

The Mac mini and MacBook use the same Blueprint. Setup identifies the model
and keeps separate backups. The MacBook uses normal macOS sleep settings
and Cloudflare One. Only the mini has the extra tunnel to the home router.
Set up one at a time so each gets fresh pairing links to the Studio.

The goal is one combined setting per Mac, no manual installers or
Cloudflare sign-in, and automatic approval of every supported permission for
the configured apps. Keep VoiceOver off, all analytics sharing off and
Siri and Apple Intelligence off, including after updates. Skip every unnecessary
screen. Some choices still require the person at the Mac. See the
[limits of the settings](../operations/mdm.md#travel-setup-choices).

## Add a new travel Mac

1. Use an Apple silicon Mac mini or MacBook. Keep a MacBook plugged in with
   its lid open. Wi-Fi works. Leave external drives named `Data` disconnected
   because setup creates that volume on the internal disk. Choose
   **English** and stop at **Select Your Country or Region**. The pairing
   picture appears here when the iPhone is nearby. There is nothing to
   scan on the language screen.
2. In [Apple Configurator](https://support.apple.com/guide/business/axm200a54d59/web)
   on the iPhone, sign in with the work account. Choose **Built-in device
   management** under **Specific** or use **Default** if it points there.
   Bring the iPhone close and scan the moving pattern on the Mac display.
   Alternatively, click **Pair Manually** on the Mac, tap **Manual Pairing**
   on the phone and enter the displayed code.
3. **Mac Added** means Apple has the Mac in inventory. Before going past
   setup after restart, [check the assignment](../operations/apple-business.md#check-the-mac-before-continuing-setup)
   in Apple Business. The Mac needs **Built-in device management** and a
   place under **Devices** on the travel list. An authorized agent can
   handle this in the signed-in browser. No serial number or Studio sync
   is needed from you.
4. Restart as prompted. If offered **Shut Down**, turn it back on afterward.
   Stay online and click **Enroll** on the **Remote Management** screen. Until
   that click Apple's website shows nothing new for the Mac. After it,
   Apple should show **Managed**. **Unassigned** in the **User** column is
   fine for this setup.

## Choices that can still appear

The settings skip every other screen that they can. These can still appear.

| Screen | Choice |
| --- | --- |
| Country, language, keyboard and dictation | United States, English (US), U.S. keyboard and English (US) dictation |
| Transfer data | Set up as new, without transferring data. Apple leaves this one out after some resets |
| Accessibility | Skip it. Command-F5 toggles VoiceOver if it keeps speaking |
| Mac login | Create the first administrator with the same short account name as on the Studio |
| Location Services | Tick **Enable Location Services on this Mac**, then click **Continue**. The Mac then sets its time zone by itself. Without the tick Apple asks for the [time zone](../operations/mdm.md#travel-setup-choices) next: click **Continue** there, and setup turns both on later |

If Apple shows any other screen, the settings came too late for it. Agree to the
terms, turn FileVault on, and skip the rest or choose **Set Up Later**. Leave
sharing off.

## After login

Setup begins while you are still on Apple's screens, as soon as the Mac is
online and approved. Once you reach the desktop, stay logged in and online.
**Setup Your Mac** opens by itself, with the first steps already done. Cloudflare
One should connect automatically. A choice between personal browsing and
organization security means the client needs a settings check. Leave the
choice unanswered and check [delivery](../operations/apple-business.md#check-delivery-after-login).
The window covers the whole screen, the Dock included, until setup is done. The
current step is open and shows what is happening. Click any earlier step to read
what it did, and scroll up to read back. If something fails, or nothing changes
for five minutes, the window says why. Setup usually carries on by itself.

To use the Mac before that, click **Set up in the background**. The window
shrinks and setup goes on. Apps and settings are still missing then and keep
appearing while you work, so wait if you can. Closing the window stops nothing:
click its icon in the Dock to bring it back.

At the end the window says **Your Mac is ready** and lists what is left for you.
Click **Start using your Mac**. Xcode can still be pending. Then three things open
one after the other, the next as soon as you have answered the last, or after five
minutes:

1. System Settings. Turn on the switch beside **Shottr**.
2. FluidVoice. Click **Set up** beside **Microphone**, then **Allow**.
3. Raycast. Click **Restore**. If the page is gone, open Raycast and run
   **Restore Automatic Backup**.

T3 Code is open behind them. Click **Allow** when macOS asks about local networks,
which agents need to sign commits, and **Confirm** to add the Studio. So that agents
can use this Mac, sign in on T3's welcome page with the same T3 account as on the
Studio, click **Continue**, then sign in to Claude.

To find the Mac if it is lost, sign in to your Apple Account in **System
Settings** and check **Find My Mac** under iCloud.

- **No window** or **Waiting for Apple** — check [delivery for this Mac](../operations/apple-business.md#check-delivery-after-login)
  before changing anything. Avoid erasing the Mac or starting another installer.
  To check without typing, open **Finder**, press **Command-Shift-C** and
  open the startup disk. Look in **Library → Management → nix-config** for
  the setup files and **Setup Your Mac**. The app is not expected in the
  regular Applications folder.
- **Setup can't fix this by itself** — the same step failed three times in a
  row. Tell an agent what the window says.
- **Wrong login** — automatic setup stopped before it changed the account.
  Check the short account name against the expected login privately.
- **Intel processor** — this setup requires Apple silicon.

## If the Mac has been reset

Erased in Apple Business, in **Devices → Inventory** → the Mac → **Erase**, a
Mac [skips the transfer screen](https://support.apple.com/124963). Nobody has
tried this here yet. First run `sudo -n /usr/bin/profiles status -type
bootstraptoken` on the Mac: it must say that the token is escrowed. If the Mac
[can't do a normal erase](https://github.com/apple/device-management/blob/release/mdm/commands/device.erase.yaml),
Apple's command can remove macOS as well. When in doubt, erase it on the Mac and
choose **Set up as new**.

Verify that Apple still shows the same Mac in built-in management and on
the travel list. If both are present, skip pairing. Then:

1. Connect Ethernet, and choose the language and country.
2. Click **Enroll** on the **Remote Management** screen. Every erased or new Mac
   asks for this click, and Apple's website changes only after it.
3. Create the login. On the Location Services screen, tick the box and click
   **Continue**.
4. The desktop appears, and **Setup Your Mac** opens by itself.

The reset on 2026-12-23 needed no click on Apple's website, the one before it
did. If no window has opened two minutes after the desktop, open **Devices → Inventory** in
Apple Business on another device and select the Mac. If it shows **Pending
Approval**, click **Approve**. [Nothing arrives before that](../operations/apple-business.md#check-delivery-after-login).

Before testing another reset, verify a way to see and control the Mac
before it joins Wi-Fi. A linked desktop app disappears with the installed
system. Apple's [remote control command](https://developer.apple.com/documentation/devicemanagement/enable-remote-desktop-command)
requires an already managed Mac. It cannot choose the first network for
an offline Mac. An external console connected to the Mac's display and
keyboard ports can cover that gap. Verify the actual picture and keyboard
input before relying on one.

## If a Mac is lost or stolen
Tell an agent. It locks the Mac through Apple Business, takes it off the list, and switches off its network keys. You don't need to be at home or touch anything.
