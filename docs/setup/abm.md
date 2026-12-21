# Set up a Mac

## The three things involved
- **Apple Business** (business.apple.com) is Apple's free service that manages your Macs. People call it the "MDM". It sends your Macs their apps and settings.
- **The list** is called "nix-config travel-mac" in Apple Business. Apple calls lists like this "Blueprints". Every Mac on the list gets everything on it:
  1. the setup package, which installs your whole configuration;
  2. the progress window, which shows each step;
  3. Cloudflare WARP, your private network;
  4. WARP's settings;
  5. Xcode;
  6. app permissions, so apps don't ask you to click "Allow";
  7. the setup keys, so the Mac can reach your passwords.
- **Agents** do nothing while you set up a Mac. They never add a Mac to the list.

## Which Macs work
Any Mac with an Apple processor: new, used, or bought from another seller. Intel Macs don't work, and the window will say so.

## Steps for a new Mac
You do this once per Mac.

**On the Mac**

1. If the Mac is already set up, erase it: System Settings → General → Transfer or Reset → Erase All Content and Settings.
2. Wait for the **Select Your Country or Region** screen. Stop there. Plug in an Ethernet cable if you can.

**On your iPhone**

3. Open **Apple Configurator**. Sign in with your Apple Business login.
4. Hold the iPhone over the Mac's screen and scan the swirl. If it won't scan, click **Pair Manually** on the Mac, tap **Manual Pairing** on the iPhone and type the code the Mac shows.
5. When it asks about device management, choose **Default**. Wait until it finishes.

**On the Mac**

6. Press **Shut Down**. Then turn the Mac straight back on.
7. Go through the setup screens. When it says your organization will manage this Mac, click **Continue**.
8. At **Apple Account**, sign in with your personal Apple Account, or skip it. Either is fine. You can always sign in later.
9. Create your login. Use the **same account name as on your other Mac**. Then log in.

**In Apple Business**

10. Add the Mac to the list. This tells Apple Business to send this Mac everything on the list. Until you do it, the Mac gets nothing.

    **First Mac only.** An agent leaves the list filled in but unsaved in Chrome. Under **Devices**, click **Add devices**, tick the new Mac and confirm. Click **Create Blueprint** to save the list.

    **For every Mac after that**, use your phone.

    - Open **business.apple.com** and sign in.
    - Go to **Devices** → **Blueprints** → **nix-config travel-mac** → **Devices**.
    - Select the new Mac. It's the one Configurator just added.
    - Tap **Save**.

**Then wait**

11. A window opens by itself and installs everything. When it says **"Your Mac is ready"**, you're done.

## What the window might say
- **"Your Mac is ready"**: done.
- **"Waiting for Apple"**: Apple is still sending the Mac's settings. This normally takes under a minute. If it lasts longer than a minute, check step 10: is the Mac on the list?
- **"This Mac's login is named … but the setup expects …"**: the login name in step 9 is wrong. Erase the Mac and start again, using the right name.
- **"This Mac uses an Intel processor…"**: this Mac can't be set up this way.

## If you reset a Mac
Do steps 1, 7, 8, 9 and 11. Skip Configurator and skip step 10: the Mac is still on the list, because the list lives in Apple Business, not on the Mac.

## If a Mac is lost or stolen
Tell an agent. It locks the Mac through Apple Business, takes it off the list, and switches off its network keys. You don't need to be at home or touch anything.
