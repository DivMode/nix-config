# Apple Business setup

[Apple Business Manager is now Apple Business](https://support.apple.com/guide/apple-business-manager/welcome/web).
Register once and wait for company verification. Both Macs use built-in
device management. The [Studio](#mac-studio) enrolls in place. Only the
[travel mini](#travel-mac-mini) goes through Setup Assistant.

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

**The owner's only step** is to open **System Settings → General → Device
Management → Sign In to Work or School Account** and sign in with the business
Managed Apple Account. The [operator](../operations/apple-business.md#studio-enrollment)
checks the enrollment method, sets the Studio's serial and rebuilds.
Apple Business delivers the Studio's privacy profile separately from the
mini's software and enrollment settings.

[Local NanoMDM](../operations/mdm.md) remains a fallback for a separate
enrollment. Do not enroll the Studio in both services.

## Travel Mac mini

The Studio prepares the [travel blueprint](../operations/apple-business.md)
for Apple Business's [built-in device management](https://support.apple.com/guide/business/enrollment-methods-axma9a72e8a5/web).
The mini enrolls through Automated Device Enrollment (ADE). **Only the owner erases a Mac. Agents never do.**

Before the wipe, the owner approves one Touch ID request **on the Studio**
to issue the mini's token and the seven-day enrollment token. A service
account cannot issue Connect tokens. The operator prepares the signed
package, network access, profiles and default assignment. Xcode follows
once Apps and Books can license it.

The owner has three steps on the mini.

1. Check the backup and choose **System Settings → General → Transfer or
   Reset → [Erase All Content and Settings](https://support.apple.com/en-us/102664)**
   on the mini.
2. At **Select Your Country or Region**, use
   [Apple Configurator](https://support.apple.com/guide/business/axm200a54d59/web)
   on a nearby iPhone signed in to Apple Business. Choose **Share Wi-Fi**
   and automatic assignment **Default**. Scan the pairing image and select
   **Shut Down** on the mini. Leave it off while the Studio assigns the
   blueprint by serial and verifies built-in management.
3. Start the mini and finish Setup Assistant, including **Remote Management**.
   Create the account with the same short name as on the Studio and sign in.

There is no Terminal command or token entry on the mini. Delivery can precede
or follow login. The bootstrap daemon waits for the console user and network,
installs the developer tools and Nix, and retrieves the mini's token through
Cloudflare Access over verified HTTPS. It caches the fallback credentials
before restoring the host configuration and running both activation stages.
Apple Business delivers Xcode without an App Store sign-in once the
organization holds a license. Setup does not wait for it: the Command Line
Tools serve until delivery, and the next rebuild sets Xcode up.
The travel host alone may use a dedicated APFS volume named `Data` in the boot
container. The checkout still lives at `/Volumes/Data/Developer/nix-config`.
The daemon records its UUID and stops if a different volume or a symlink
occupies the expected path. It never reformats or replaces a volume.

As on any new Mac, `kubeconfigs.sh` skips projects that have yet to be
cloned. Their kubeconfigs arrive after cloning those projects and rebuilding.

The operator verifies the [completion marker and profiles](../operations/apple-business.md#completion-and-retirement)
and retires enrollment credentials. The [typed bootstrap](new-mac.md#travel-mac-mini)
is a recovery fallback only, with the Data volume mounted and Connect reachable.

Apple supervises Macs added through Configurator when they enroll. Built-in
device management has no separate **Mandatory** or **Prevent unenrollment**
setting. Apple's [30-day provisional period](https://support.apple.com/guide/deployment/depb5ae24c4a/web)
still applies after assignment and enrollment. During that window, an
administrator on the mini can release it from Apple Business and remove
management. Afterward the mini stays managed and enrolls again after a wipe.
