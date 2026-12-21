# Apple Business setup

[Apple Business Manager is now Apple Business](https://support.apple.com/guide/apple-business-manager/welcome/web).
Register once and wait for company verification. The [Studio](#mac-studio)
enrolls in place. Check [travel mini readiness](#travel-mac-mini) before
making any changes to the mini.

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

**Do not erase the mini for automatic setup.** There is no confirmed way
to deliver the travel settings during setup while keeping personal iCloud
and avoiding a per-Mac assignment. Only the owner may erase a Mac.

Adding the mini with [Apple Configurator](https://support.apple.com/guide/business/axm200a54d59/web)
puts it in Apple Business. The [default for new Macs](../operations/apple-business.md#rebuild)
selects who manages it. The mini still needs a separate assignment to get
the installer, network settings, privacy permissions and Xcode.

[Assigning the settings bundle to the work account](https://support.apple.com/guide/business/axm0d43737a4/web)
could also send it to another Mac associated with that account. [Apple also says](https://support.apple.com/guide/business/axma9a72e8a5/web)
that signing in with the work account during Setup Assistant makes it the
only iCloud account on the Mac. Personal iCloud storage would be unavailable.

The [manual recovery procedure](new-mac.md#travel-mac-mini) assumes the
`Data` volume is mounted and the credential service is reachable. The
travel host alone may use a dedicated APFS volume named `Data` in the boot
container. Its checkout still lives at `/Volumes/Data/Developer/nix-config`.

If a Mac added through Configurator enrolls, Apple's
[30-day provisional period](https://support.apple.com/guide/deployment/depb5ae24c4a/web)
applies. Keep the Mac in Apple Business.
