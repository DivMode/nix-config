# ADR 0002: How Macs are managed and set up

- Status: accepted
- Date: 2026-12-20
- Read this before changing anything under `modules/darwin/apple-business/`,
  `bootstrap/`, `scripts/bootstrap.sh` or the setup guides. It records what
  the owner requires, what was tried and rejected, and why. The step-by-step
  runbook is [operations/apple-business.md](../operations/apple-business.md);
  when the two disagree, this record states the intent and the runbook is
  fixed to match.

## The owner's requirements

These are decisions, not preferences. Do not reopen them.

1. **Apple Business is the only device management.** Apple's free built-in
   management in Apple Business, driven from this repository through the
   Apple Business API. No self-hosted MDM: the local server was removed in
   #509.
2. **No per-Mac input from the owner.** Never ask for, or design around, a
   serial number or any other device identifier.
3. **Nothing watches for new Macs.** No poller on the Studio, no webhook
   receiver, no Cloudflare Worker. These were rejected permanently, not as a
   fallback.
4. **No secrets typed or pasted during setup.**
5. **The personal Apple Account and iCloud stay usable on every Mac.** The
   business login (the organization's Managed Apple Account) is never signed
   in during a Mac's first setup screens.
6. **The travel mini's management cannot be removed** once Apple's
   provisional period ends, so a stolen mini can be locked and erased.
7. **First setup shows real progress.** A swiftDialog window lists every step
   and says exactly what is downloading, building or installing, so a slow
   step never looks hung.
8. **The installer is private.** It is hosted in the company's Cloudflare R2
   behind an unguessable path. The path lives only in Connect, the ignored
   `local.nix` and Apple Business, never in this public repository, a commit,
   a PR, an issue or chat.
9. **Plain words to the owner.** Say what an Apple Business object does, not
   its name ("the mini's settings bundle", not "blueprint"). Report state as
   facts; don't end messages with go/no-go verdicts about what the owner may
   do with their own Mac.

## Facts from Apple that shape the design

| Fact | Consequence | Source |
| --- | --- | --- |
| A Managed Apple Account used during Setup Assistant "becomes the only iCloud account on the device", Macs included. | User-based automated enrollment breaks requirement 5. | [Enrollment methods](https://support.apple.com/guide/business/axma9a72e8a5/web) |
| Settings bundles assigned to a device need Automated Device Enrollment; account-driven enrollment (System Settings → Device Management) gets the bundles assigned to the user. | The Studio and the mini use different routes. | [Enrollment methods](https://support.apple.com/guide/business/axma9a72e8a5/web), [Apply Blueprints](https://support.apple.com/guide/business/axm0d43737a4/web) |
| Apple refuses a settings bundle with no members (409 `MISSING_MEMBERS`). | A device bundle can only be created once its Mac is in Apple Business. | Observed from the API, 2026-12-20 |
| The API's webhook events are attribute, migration, assigned-server and warranty changes. There is no "device added" event. | Nothing can be told reliably that a Mac was just added. | [WebhookEventType](https://developer.apple.com/documentation/applebusinessapi/webhookeventtype) |
| The API cannot create packages; only the web page can. | Registering a new installer version needs one pass in the signed-in Apple Business web page. | Apple Business API reference (packages are read-only) |
| A package that cannot update itself needs a new URL for each new version. | Each installer version gets its own path under the private prefix; the old one stays until Apple Business points at the new one. | [Deploying packages](https://support.apple.com/guide/business/axmeeed343b0/web) |
| Any Apps and Books permission on an API role force-enables viewing and editing the subscription payment method. | The owner approved those two billing permissions so the sync can find Xcode. The role has 32 of 54 permissions; editing device-management-service assignments is still off. | Apple Business role editor, tested 2026-12-20 |
| Apps and Books licenses even free apps only after the organization's tax status is set. | Tax status is set; Xcode is licensed. | [Tax status](https://support.apple.com/guide/business/axmb43b66449/web) |
| Screen Recording, Input Monitoring and Microphone can only be denied by a privacy profile, never granted. | The owner grants those once on the Studio while at the screen. Everything grantable goes in the privacy profile. | Apple PPPC payload reference |
| Configurator-added devices have a 30-day provisional period during which they can be released. | The mini's management becomes non-removable after 30 days. | [Add devices with Apple Configurator](https://support.apple.com/guide/business/axm200a54d59/web) |

## The design

### Mac Studio (already set up, headless)

- Enrolled once by the owner signing in with the business login under System
  Settings → General → Device Management (account-driven enrollment). The
  personal iCloud stays.
- Gets the settings bundle assigned to the owner as a user. That bundle holds
  only content that is safe on any of the owner's Macs: apps and the privacy
  profile. It holds **no** credentials and no network settings.

### Travel Mac mini (erased and set up fresh)

1. The owner adds it with Apple Configurator on the iPhone, signed in with the
   business login. Apple Business's default sends new Macs to built-in
   management.
2. An agent attaches the mini's own settings bundle to it once, finding the
   newly added Mac in Apple Business itself. No serial comes from the owner
   and nothing runs in the background waiting for it.
3. The owner goes through the normal setup screens and may sign in with their
   **personal** Apple Account there. Management is attached to the Mac, not
   to an account.
4. The mini's bundle delivers Cloudflare One (WARP) and its settings, the
   signed nix-config installer, swiftDialog, Xcode, the privacy profile and a
   temporary profile with the first credentials (Connect, Access, WARP).
5. The installer refuses any Mac that is not a Mac mini, and does nothing on
   a Mac that already has a nix-darwin system. It copies the first
   credentials to root-only storage, then installs Nix, clones this
   repository and runs the normal setup, with the progress window open.
6. After the mini reports done, an agent removes the credential profile from
   the bundle, revokes the temporary grant and rotates anything it exposed. A
   step that needs the owner's Touch ID is announced first.

The credentials are readable in managed preferences for the short time
between delivery and the installer's copy, on a freshly erased single-user
Mac. That window is the accepted residual risk.

### Loss or theft

Lock and erase through Apple Business, revoke the mini's Connect token and
WARP registration. The runbook's "Loss or theft" section has the steps.

## Rejected approaches

| Approach | Why it was rejected |
| --- | --- |
| Self-hosted MDM on the Studio (NanoMDM) | Redundant once Apple Business manages the Macs; removed in #509. |
| Predeclaring the mini's serial in `local.nix` | Requirement 2. |
| Studio watcher polling Apple Business for the new Mac | Requirement 3. |
| Cloudflare Worker receiving Apple Business webhooks | Requirement 3, permanently. Apple also has no "device added" event. |
| "Power the mini off after Configurator until the Studio runs" | Rejected by the owner; it came only from the serial design. |
| Settings bundle assigned to the owner's user for the mini (user-based automated enrollment) | Requirement 5: the business login would become the mini's only iCloud account. |
| Pasting a setup code or token into the setup window | Requirement 4. Also needs a tunnel that is not up yet on a fresh Mac. |
| Delivering a decryption certificate through management | Apple does not guarantee that only root can use it, both Macs would receive it, and portal readers can view payload contents. |
| Pinning Xcode's App Store ID to avoid reading the app list | Superseded once the owner approved the billing permissions; reverted in #503. |
| Granting the API key device-management-service edit | Not approved; the default "new Macs go to built-in management" is checked, not written. |
| Granting TCC permissions by editing TCC.db or disabling SIP | Not allowed on this Mac. |
