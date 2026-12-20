# Apple Business setup

[Apple Business Manager is now Apple Business](https://support.apple.com/guide/apple-business-manager/welcome/web).
Register once. Wait for company verification and NanoMDM support for
Automated Device Enrollment (ADE) before erasing either Mac. Enroll the
travel Mac mini first and the Mac Studio later.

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

## Connect the MDM server

Every [rebuild](../operations/rebuild.md) of the Mac running the MDM server
publishes its ADE public key certificate at
`/private/var/lib/nix-mdm-public/dep.pem`. It is made once and kept, so the
upload is not repeated at the yearly token renewal.

1. In Apple Business, open **Devices → Management Services** and choose
   **Set Up** (Apple's [guide](https://support.apple.com/guide/business/axm1c1be359d/web)
   calls it **Get Started** the first time). Choose **Connect external
   device management**.
2. Name the service NanoMDM. **Deselect Allow this service to release
   devices**: Apple turns it on by default
   ([release devices](https://support.apple.com/guide/business/release-devices-axmec4d28461/web)).
   With it off, the server cannot release a Mac from Apple Business unless
   an administrator turns it back on.
3. Upload `dep.pem` and download the service token. An agent stores the token
   through Connect. The NanoDEP change that reads it is still to come.

## Add each Mac

Neither purchase was linked to the company. The current
[profile-based enrollment](../operations/mdm.md) already
[supervises Macs on macOS 11 or later](https://support.apple.com/guide/deployment/dep1d89f0bff/web).
You must still [erase each Mac again](https://support.apple.com/guide/business/axm200a54d59/web)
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

## The first 30 days

The Mac is enrolled, supervised and usable from day one. There is no waiting
period. Apple's [30-day provisional period](https://support.apple.com/guide/deployment/depb5ae24c4a/web)
starts after assignment and enrollment both succeed. During that window the
user can release the Mac from Apple Business, supervision and NanoMDM.
Afterward, with [Prevent unenrollment](https://support.apple.com/guide/deployment/dep73069dd57/web)
enabled, the user can no longer remove enrollment on the Mac.

While assigned, the Mac [enrolls again after a wipe](https://support.apple.com/guide/security/secc2cd563ef/web).
MDM supports [remote lock and erase](https://support.apple.com/guide/deployment/device-management-command-list-dep789n2k1qp/web).
