# Apple Business setup

[Apple Business Manager is now Apple Business](https://support.apple.com/guide/apple-business-manager/welcome/web).
Register once and wait for company verification. The travel Mac mini then
enrolls in Apple Business's built-in device management
([Travel Mac mini](#travel-mac-mini)). The Mac Studio is not erased or
enrolled for now; [Mac Studio through NanoMDM](#mac-studio-through-nanomdm)
is kept for a possible later move.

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

## Travel Mac mini

For the trip, the mini enrolls in Apple Business's own
[built-in device management](https://support.apple.com/guide/business/enrollment-methods-axma9a72e8a5/web)
through Automated Device Enrollment (ADE). It is supervised and its management
cannot be removed once the provisional period below ends. If it is lost or
stolen, it can be locked or erased from Apple Business. Leave the Mac Studio
as it is, without erasing or enrolling it. **Only the owner erases a Mac.
Agents never do.**

You need an iPhone with iOS 16 or later and
[Apple Configurator](https://support.apple.com/guide/business/axm200a54d59/web),
signed in with your Apple Business login.

1. Check your backup. On the mini, choose **System Settings → General →
   Transfer or Reset →
   [Erase All Content and Settings](https://support.apple.com/en-us/102664)**.
2. When the mini restarts, choose the language in Setup Assistant.
   **Stop at Select Your Country or Region.** If you go past it, restart the
   mini.
3. Connect the iPhone to Wi-Fi. In Apple Configurator on the iPhone, choose
   **Share Wi-Fi** and set automatic assignment to **Default**. Apple Business
   already uses built-in device management as the Mac default. **None** would
   leave the mini unassigned. Bring the iPhone close to the mini and scan the
   pairing image. When Configurator finishes, click **Shut Down** on the mini.
4. In Apple Business, open the mini under **Devices**. Wait until it shows
   that it is assigned to built-in device management. Do not start the mini
   before then.
5. Start the mini and continue Setup Assistant. At **Remote Management**,
   continue; if it asks for an account, use your Apple Business login. Create
   the macOS account with the same short name as on the Studio.
6. Set up nix-config on the mini as in
   [New Mac setup](new-mac.md#travel-mac-mini), with `--host travel-mac`.

Once the Apple Business API item is configured, each rebuild keeps the
mini's privacy profile and blueprint up to date. There is nothing to upload
or assign by hand. [Agent operations](../operations/apple-business.md)
cover the initial API setup and recovery.

The mini then shows the profiles from its blueprint under **System Settings →
General → Device Management**. An agent checks them with
`sudo -n /usr/bin/profiles show -type configuration`, so you are not asked
to do it.

Apple supervises Macs added through Configurator when they enroll. Built-in
device management has no separate **Mandatory** or **Prevent unenrollment**
setting. Apple's [30-day provisional period](https://support.apple.com/guide/deployment/depb5ae24c4a/web)
still applies after assignment and enrollment. During that window, an
administrator on the mini can release it from Apple Business and remove
management. Afterward the mini stays managed and enrolls again after a wipe.

## Mac Studio through NanoMDM

**Not for the Mac mini, and not in use yet.** This applies only if the Studio
later moves to Automated Device Enrollment with NanoMDM instead of built-in
device management; nothing here needs doing now.

Neither purchase was linked to the company. The current
[profile-based enrollment](../operations/mdm.md) already
[supervises Macs on macOS 11 or later](https://support.apple.com/guide/deployment/dep1d89f0bff/web).
You must still [erase the Studio again](https://support.apple.com/guide/business/axm200a54d59/web)
to add it manually for ADE. **Only the owner erases a Mac. Agents never do.**

The Mac needs Apple silicon or an Apple T2 Security Chip and macOS 12.0.1
or later. Use an iPhone with iOS 16 or later and [Apple Configurator](https://support.apple.com/guide/business/axm200a54d59/web).

1. Connect the iPhone to Wi-Fi with internet access. Sign in to
   Configurator with your [Organization Administrator](https://support.apple.com/guide/business/default-roles-and-permissions-axm27678acfb/1/web/1)
   Managed Apple Account. Choose **Share Wi-Fi** and set automatic assignment
   to **None**.
2. Check your backup. In **System Settings → General → Transfer or Reset**,
   choose [Erase All Content and Settings](https://support.apple.com/en-us/102664).
   On macOS 12, use the **System Preferences** menu.
3. When the Mac restarts, choose the language in Setup Assistant.
   **Stop at Select Your Country or Region.** If you go past it, restart the Mac.
4. Bring the iPhone close and scan the pairing image on the Mac. Configurator
   shares the Wi-Fi settings and adds the Mac to Apple Business. When done,
   click **Shut Down** on the Mac.
5. In Apple Business, select the Mac under **Devices → Inventory**. Choose
   [Assign Device Management](https://support.apple.com/guide/business/assign-reassign-or-unassign-devices-axmf500c0851/web)
   → **NanoMDM → Continue → Confirm**.
6. Wait until NanoMDM reports the Mac's ADE profile as assigned, not merely
   listed in its device inventory. Then start the Mac. Complete
   [Remote Management](https://support.apple.com/guide/deployment/manage-setup-assistant-depdeff4a547/web)
   and finish Setup Assistant as in [New Mac setup](new-mac.md).

## The first 30 days with NanoMDM

The Mac is enrolled, supervised and usable from day one. There is no waiting
period. Apple's [30-day provisional period](https://support.apple.com/guide/deployment/depb5ae24c4a/web)
starts after assignment and enrollment both succeed. During that window the
user can release the Mac from Apple Business, supervision and NanoMDM.
Afterward, with [Prevent unenrollment](https://support.apple.com/guide/deployment/dep73069dd57/web)
enabled, the user can no longer remove enrollment on the Mac.

While assigned, the Mac [enrolls again after a wipe](https://support.apple.com/guide/security/secc2cd563ef/web).
MDM supports [remote lock and erase](https://support.apple.com/guide/deployment/device-management-command-list-dep789n2k1qp/web).
