# Apple Business setup

[Apple Business Manager is now Apple Business](https://support.apple.com/guide/apple-business-manager/welcome/web).
Register once and wait for company verification. The [Studio](#mac-studio)
enrolls in place. Check [travel Mac readiness](../operations/apple-business.md#rebuild) before
making any changes to the travel Mac.

## Register the company

1. Choose **Get Started** at [Apple Business](https://business.apple.com/).
   Have the company's legal name, address, country or region, time zone,
   phone number and website ready. The [sign-up form](https://support.apple.com/guide/business/axm402206497/web)
   lists the website as optional.
2. For the [first Organization Administrator](https://support.apple.com/guide/business/requirements-axm6d9dc7acf/web),
   use your legal first and last name, work phone and a work email address
   never used for an Apple Account. Enter the email and phone codes and
   accept the terms.
3. In **Settings → Organization → Verify Now**, use
   [two verification methods](https://support.apple.com/guide/business/axm402206497/web).
   Use the company's existing D-U-N-S number for **Business ID** (Apple also
   accepts an EIN). Then add a DNS TXT record, select the company's app in
   App Store Connect or upload an official document such as a business license.
   Select **Send for Review**.

Apple must approve the company within **60 days of sign-up**. Review can take
up to five business days, longer at busy times.

## Mac Studio

The Studio uses [Account-driven Device Enrollment](https://support.apple.com/guide/business/axma9a72e8a5/web)
as an organization-owned Mac. This supervises the Mac and keeps the
existing account, applications and data. Leave the Studio intact.

Open **System Settings → General → Device Management → Sign In to Work
or School Account** and sign in with the work account. Apple's
[account assignment](../operations/apple-business.md#studio-enrollment)
delivers the Studio's privacy settings. Personal iCloud stays available.

## Travel Mac mini

This setup is for **any Apple silicon Mac** added with Apple Configurator.
New, second-hand and reseller purchases use the same `travel-mac` setup
until individual configurations are available. Check [readiness](../operations/apple-business.md#rebuild)
first. Only the owner erases a Mac. [Apple requires a previously configured
Mac to be erased first](https://support.apple.com/guide/business/axm200a54d59/web).
Back it up before erasure. A new Mac already at setup can start there.
You choose each Mac once in Apple Business. Every Mac on the travel
list gets the same credentials. They remain available across resets.
[Separate credentials per Mac](../operations/apple-business.md#host-and-api-setup)
are a future improvement.

For the local login in step 9, use the usual short account name so it
matches the [saved Mac configuration](../../scripts/restore-local.sh).

The owner may sign in to their personal Apple Account at any point; nothing in this setup requires skipping it.

**On the mini**

1. If it is already set up, erase it: System Settings → General → Transfer or Reset → Erase All Content and Settings.
2. Stop at the Country or Region screen. Connect Ethernet if you can.

**On the iPhone**

3. Open Apple Configurator, signed in with the Apple Business login.
4. Hold the iPhone over the mini's screen and scan the swirl, or tap "Pair Manually" and type the code the mini shows.
5. For device management, choose Default and let it finish.
6. On the mini, press Shut Down, then turn it straight back on.

**On the mini**

7. Go through the setup screens. When it says this Mac will be managed by your organization, continue.
8. At Apple Account, sign in with your personal Apple Account, or skip it. Either works.
9. Create your login account and log in.

**In Apple Business (first Mac: an agent does this in the one signed-in visit)**

10. Add the Mac to the "nix-config travel-mac" list. For every later Mac, this is the owner's one tap.

**Then**

11. The setup window opens by itself and installs everything, ending with "Your Mac is ready". If it shows "Waiting for Apple" for more than a minute, the Mac isn't on the list yet: do step 10.

### What the window shows

If the Mac is [already on the list](../operations/apple-business.md#choosing-travel-macs),
leave it there. The one-minute reminder measures elapsed time. Apple can
still be delivering settings to a listed Mac.

**Setup Your Mac** opens when Apple delivers the installer and the window
app to a logged-in Mac. If the settings arrive later, the window says

> **Waiting for Apple**
>
> Apple is still sending this Mac's setup settings from the "nix-config travel-mac" list in Apple Business. This normally takes a few minutes. Setup continues by itself as soon as they arrive.

After 60 seconds the window adds this line.

> Still waiting? In Apple Business, check that this Mac is on the "nix-config travel-mac" list.

Setup continues automatically through **Your Mac is ready**. Xcode can finish
downloading separately.

[Apple requires no work account](https://support.apple.com/guide/business/axma9a72e8a5/web)
when the travel Mac gets its settings directly. Keep it enrolled during
Apple's [30-day provisional period](https://support.apple.com/guide/deployment/depb5ae24c4a/web).

The [manual recovery procedure](new-mac.md#travel-mac) assumes the
travel host's dedicated APFS volume named `Data` is mounted. Its checkout
lives at `/Volumes/Data/Developer/nix-config`.
