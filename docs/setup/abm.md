# Apple Business setup

[Apple Business Manager is now Apple Business](https://support.apple.com/guide/apple-business-manager/welcome/web).
Register once and wait for company verification. The [Studio](#mac-studio)
enrolls in place. Check [travel Mac readiness](#travel-mac) before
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

## Travel Mac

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

1. Add the Mac with [Apple Configurator on iPhone](https://support.apple.com/guide/business/axm200a54d59/web).
   Choose **Default** for device management. At the end, click **Shut Down**
   and turn the Mac straight back on.
2. Continue setup immediately. Create the local account with the usual short
   name, choose **Set Up Later** on the Apple Account screen and log in.
3. Sign in to your personal Apple Account in System Settings whenever you like.

The [first Mac](../operations/apple-business.md#choosing-travel-macs)
is added to the travel settings list during the one-time Apple Business
session. For each later Mac, open [Apple Business](https://business.apple.com/)
on your phone after Configurator. Under **Devices → Blueprints** (lists of
apps and settings), select **nix-config travel-mac → Devices**, add just
that Mac and save. You can do this while setup runs or after login.

**Setup Your Mac** opens when Apple delivers the installer and the window
app to a logged-in Mac. If the settings arrive later, the window says

> **Waiting for Apple**
>
> Apple is still sending this Mac's setup settings from the "nix-config travel-mac" list in Apple Business. This normally takes a few minutes. Setup continues by itself as soon as they arrive.

After 15 minutes the window adds this line.

> Still waiting? In Apple Business, check that this Mac is on the "nix-config travel-mac" list.

Setup continues automatically through **Your Mac is ready**. Xcode can finish
downloading separately.

[Apple allows personal sign-in after enrollment](https://support.apple.com/guide/business/axma9a72e8a5/web)
when the travel Mac gets its settings directly. There is no work-account login on
this Mac. Keep it enrolled during Apple's [30-day provisional period](https://support.apple.com/guide/deployment/depb5ae24c4a/web).

The [manual recovery procedure](new-mac.md#travel-mac) assumes the
travel host's dedicated APFS volume named `Data` is mounted. Its checkout
lives at `/Volumes/Data/Developer/nix-config`.
