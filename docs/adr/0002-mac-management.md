# ADR 0002: How Macs are managed and set up

- Status: accepted
- Date: 2026-12-20
- Read this before changing anything under `modules/darwin/apple-business/`,
  `bootstrap/`, `scripts/bootstrap.sh` or the setup guides. The owner's steps
  are [Set up a Mac](../setup/abm.md#set-up-a-mac); the agents' runbook is
  [operations/apple-business.md](../operations/apple-business.md). When they
  disagree with this record, this record is the intent and they get fixed.

## Words used here

- **Apple Business**: Apple's free website for company devices
  (business.apple.com). It includes Apple's own device management (MDM).
- **Blueprint**: Apple Business's name for a settings bundle: a list of apps,
  installers and settings, plus the Macs or people that get them.
- **Apple Configurator**: Apple's iPhone app that adds a Mac to Apple Business
  by pointing the phone at the Mac's first setup screen.
- **nix-config**: this repository. It sets up everything on a Mac after
  Apple's part is done, and it also writes the Blueprints' contents through
  the Apple Business API.

## Who does what

| Apple Business does | nix-config does |
| --- | --- |
| Puts a Mac under management on its first setup and makes that hard to remove | Installs and configures everything else: tools, apps, shell, settings, background jobs |
| Remotely locks or erases a lost Mac | Keeps all of it in Git, reviewed, identical on every Mac |
| Grants privacy permissions (only Apple's management can) | Writes the Blueprints' contents to Apple Business |
| Installs our installer and Xcode on a new Mac | Is what our installer installs and runs, Cloudflare One included |

## The owner's requirements

These are decisions. Do not reopen them.

1. **Apple Business is the only device management.** No self-hosted MDM; the
   local server was removed in #509.
2. **The Studio is not needed for any other Mac.** It is a headless server and
   the owner travels. Setting up, resetting or protecting any other Mac must
   work with the Studio off and with no Touch ID.
3. **No serial numbers or other device IDs from the owner.**
4. **Nothing watches for new Macs:** no poller on the Studio, no webhook
   receiver, no Cloudflare Worker, no scheduled cloud job.
5. **No secrets typed or pasted during setup.**
6. **The personal Apple Account works normally.** Sign in to it whenever you
   like, including on the setup screens' Apple Account step. Nothing in this
   setup requires skipping it; with management attached to the Mac, Apple
   says "No Managed Apple Account is required"
   ([Enrollment methods](https://support.apple.com/guide/business/enrollment-methods-axma9a72e8a5/web)).
   The business login is never used on a Mac's first setup screens.
7. **Any Apple silicon Mac works**, any model, new or used. Intel Macs are not
   supported.
8. **Setup shows real progress**: a window naming every step and what is
   downloading, building or installing. Since 1.1.4 it is our own, inside the
   installer; swiftDialog is gone.
9. **The installer's download address stays private.** It lives only in
   Connect, the ignored `local.nix` and Apple Business, never in this public
   repository, a commit, a PR, an issue or chat.
10. **Plain words to the owner.** Explain Apple terms; don't give go/no-go
    verdicts about what the owner may do with their own Mac.
11. **Management never comes off a Mac**, not even briefly, until the owner
    says so (2026-12-21). No agent unenrolls, unassigns or releases a Mac.
12. **Updating an installer includes removing the old one** from Apple
    Business, once Apple shows no Mac uses it (2026-12-21).
13. **No permission or password boxes.** Every app gets every permission Apple
    lets management grant, and an administrator is not asked for a password
    (2026-12-22). [mdm.md](../operations/mdm.md#administrator-password-boxes)
    lists what still asks. The cost: anyone at an unlocked screen can change
    protected settings, possibly including removing management.
14. **Changes are tested on the mini**, not on a virtual Mac on the Studio.

## How a Mac gets set up

The owner's steps are in one place only:
[Set up a Mac](../setup/abm.md#set-up-a-mac). They cover which Macs work, every
step, what each progress-window message means, resets and a stolen Mac. This
record does not repeat them; it gives the decisions those steps rest on.

- **The owner adds each new Mac to the "nix-config travel-mac" Blueprint,
  once.** It is one tap in Apple Business, because Apple has no setting that
  does it automatically (see the facts below). **No agent adds a Mac to a
  Blueprint on its own.** An agent does it only when the owner tells it to,
  for that Mac. For the first mini, on 2026-12-21, the owner told the agent
  "fix it for the mini only", and it did.
- **Agents do nothing while a Mac is being set up.** Apple Business delivers
  everything; nothing on the Studio or in the cloud takes part.
- **A reset needs no re-adding.** The Mac stays in Apple Business and on its
  Blueprint.
- **The very first Mac.** Apple refuses to save a Blueprint with no Macs in
  it. In the one Apple Business visit, an agent prepares everything except
  devices: the API key permission, the new installer, Xcode automatic
  install and the Blueprint's contents. If Apple won't save the
  Blueprint without a Mac, the agent stops at the device picker without
  saving, and the owner picks the mini and saves.
- **Configurator's "Shut Down" button is Apple's design.** Every Configurator
  add on a Mac ends with it
  ([Apple's steps 5–7](https://support.apple.com/guide/business/axm200a54d59/web)).
  The Mac is turned straight back on; nothing is waited for.

### What the installer does

- Skips any Mac that already has nix-config set up, and stops with a plain
  message on an Intel Mac.
- Copies the setup keys (Connect, Cloudflare Access, Cloudflare One) to a
  place only the system can read.
- Installs Nix, downloads this repository and runs the normal setup, showing
  each step in the progress window.
- Runs `main`'s copy of the setup script on every attempt, so a fix to that
  script needs no new installer. It finishes on the commit it started with, and
  a failed attempt starts again after 30 seconds.
- Every Mac without its own configuration gets the travel Mac
  configuration. A Mac Studio is meant to default to the headless-server
  configuration; that needs the per-model list in #510.

### The keys stay in the Blueprint

The setup keys stay in the travel Mac's Blueprint permanently, so a reset or
a new Mac sets itself up anywhere, with nobody at the Studio. Removing them
after setup would need someone at the Studio with Touch ID for every reset,
which breaks requirement 2.

### The Mac Studio

The current Studio is not erased. It joins once, with the business login,
under System Settings → General → Device Management. Its Blueprint holds only
what is safe on any Mac: apps and the privacy settings. No keys.

### A lost or stolen Mac

All of this is done remotely by an agent, with no Touch ID:

1. Lock it through Apple Business.
2. Remove it from the Blueprint, so an erased Mac receives no keys.
3. Cancel the Cloudflare One and Cloudflare Access keys. That cuts the
   private routes home, so the 1Password key on the Mac reaches nothing.
   Deleting that 1Password key can wait until the owner is home.

**Activation Lock is off, and no way to turn it on was found** while a Mac is
under Apple's built-in management. On 2026-12-21 an agent checked the mini's
pages, the management settings and all 20 kinds of Mac settings in Apple
Business: it shows the status and has no switch. So protection starts when
the owner reports the theft and the Mac is next online. Before that, a thief
could erase the Mac, set it up again and receive the setup keys.

## What has been proven on a real Mac

The first mini finished setup on 2026-12-22 with installer 1.1.4, read on the
mini itself:

- Apple delivered the installer. It ran once, in two minutes, without an error.
  Earlier versions had already installed most of the system, so this was not a
  setup from an empty Mac.
- The Mac is enrolled and its settings are installed. It runs the travel
  configuration built from `main`, and Cloudflare One reaches Connect at home.

After that run the owner still saw boxes: the network share asking to connect,
macOS asking for the password to that share's saved login, and "downloaded from
the internet" for two apps. The shares now mount without a window, and the two
app boxes were left over from before setup cleared that mark. Whether a Mac set
up from empty shows none is proven only by the reset below.

Microphone, camera, location and screen recording stay one approval per app on
each Mac. No management profile can grant them, and macOS 27's combined box needs
a delivery method Apple Business does not accept (checked 2026-12-22).

Not proven yet: an erase and rejoin, 1.1.4 on an empty Mac, and recovery after a
restart or power cut. The owner resets the mini as the full test. The Studio
joins Apple Business only after that (2026-12-22).

## Facts from Apple behind these decisions

| Fact | What it means here | Source |
| --- | --- | --- |
| A Blueprint can target users, user groups or specific devices. There is no default Blueprint and no "all new devices" option. | Someone has to add each new Mac to its Blueprint once. | [Apply Blueprints](https://support.apple.com/guide/business/apply-blueprints-axm0d43737a4/web) |
| The only automatic default is which management service new Macs go to, not which Blueprint. | Ours sends every new Mac to Apple's built-in management. | [Assign devices](https://support.apple.com/guide/business/assign-reassign-or-unassign-devices-axmf500c0851/web) |
| "Approve recently added devices for management without manual review" only skips a confirmation for devices already added to a device Blueprint. | It does not add new Macs to a Blueprint. | [Enrollment methods](https://support.apple.com/guide/business/enrollment-methods-axma9a72e8a5/web) |
| Configurator-added Macs appear in an "Apple Configurator" group under Devices. | That is where the owner finds the new Mac for the one tap. | [Add devices with Apple Configurator](https://support.apple.com/guide/business/add-devices-using-apple-configurator-axm200a54d59/web) |
| The business login used on the first setup screens "becomes the only iCloud account on the device". | Signing in with the business login there would lock out the personal iCloud, so it is never done. | [Enrollment methods](https://support.apple.com/guide/business/enrollment-methods-axma9a72e8a5/web) |
| The Apple Business API's notifications cover attribute, assigned-service and warranty changes. There is no "device added" notification. | Nothing can be told reliably that a Mac was added. | [WebhookEventType](https://developer.apple.com/documentation/applebusinessapi/webhookeventtype) |
| Whoever is using a Configurator-added Mac can remove it from management during a 30-day provisional period. | Never accept that offer on the Mac. Management locks in after the 30 days. | [Add devices with Apple Configurator](https://support.apple.com/guide/business/add-devices-using-apple-configurator-axm200a54d59/web) |
| A package that cannot update itself needs a new address for each new version. | Each installer version gets its own private path. | [Deploying packages](https://support.apple.com/guide/business/axmeeed343b0/web) |
| Any Apps and Books permission for the API key turns on viewing and editing the payment method too. | The owner approved that, so nix-config can find Xcode. Nothing is ever bought or changed on billing. | Apple Business role editor, tested 2026-12-20 |
| Screen Recording, Input Monitoring and Microphone can only be denied by a privacy profile, never granted. | The owner allows those once on the Studio, at the screen. | Apple's privacy profile reference |

## Other people with the same gap

No public request was found asking Apple for a default Blueprint for new
devices. The closest one asks Apple to tell management services when devices
are added, so admins don't have to check by hand:

- [Apple Developer Forums 831892](https://developer.apple.com/forums/thread/831892),
  June 2026: "Currently MDM must poll Apple Business for device assignments in
  order to detect any changes … Current best practice is to just manually sync
  every time devices are added, but it's easy for admins to forget." An Apple
  product manager replied: "Thank you for your Feedback ID. The team will take
  look!"

Paid management products (for example Jamf Pro's "Automatically assign new
devices" enrollment option) have this built in. Using one would replace
Apple's free built-in management, which requirement 1 rules out.

## Open questions

- **Dropping Cloudflare One from the travel Mac.** The installer's first
  Connect lookup already goes to the cloud copy of Connect behind Cloudflare
  Access (`scripts/bootstrap.sh`), with no Oracle admin or SSH key.
  Cloudflare One stays for now because the private route home, and the
  tools that use it, still need it. Removing it would mean moving those
  off the home route first. Not decided.
- **Rejoining after an erase:** Apple strongly implies a Mac in Apple Business
  rejoins and gets its Blueprint back, but doesn't say it outright. Confirm on
  the first real reset.
- **Per-model defaults** (Mac Studio → server configuration): #510.
- **Configurator's holding list.** After the Configurator add, the first
  mini sat in Apple Business's "Apple Configurator" list with 0 Macs in
  built-in management. It had to be moved to built-in management by hand
  before its Blueprint could reach it. Find out whether the Mac default
  should do that by itself, or whether moving it is part of the owner's one
  step for every new Mac.

## Rejected approaches

| Approach | Why |
| --- | --- |
| Self-hosted MDM on the Studio | Redundant with Apple Business; removed in #509. |
| Saving each Mac's serial number in `local.nix` | Requirement 3, and the Studio did the assigning (requirement 2). |
| The Studio, an agent or a cloud job watching for new Macs | Requirements 2 and 4. |
| Cloudflare Worker receiving Apple Business notifications | Requirement 4, and Apple has no "device added" notification. |
| Powering a Mac off after Configurator until the Studio runs | Came only from the serial design. |
| Business login on the first setup screens (Blueprint by user) | Requirement 6: it would become the Mac's only iCloud account. |
| Business login after setup for the travel Mac | Management can be removed and doesn't come back after a reset; the Studio would also get the keys. |
| Pasting a setup code during setup | Requirement 5. |
| Removing the keys after setup | Every reset would need Touch ID at the Studio (requirement 2). |
| Delivering a decryption certificate through management | Apple doesn't guarantee only the system can use it, and every Mac would get the same one. |
| Mac mini only | Requirement 7. The real protection for an existing Mac is "skip if already set up". |
| A paid management product with automatic assignment | Requirement 1. |
| Granting privacy permissions by editing macOS's permission database or turning off SIP | Not allowed on this Mac. |

## API key permissions

The nix-config API key's role has 32 of 54 permissions. This includes the
Apps and Books and payment-method permissions the owner approved. The owner
also approved the permission to change which management service new Macs go
to; it is enabled in the next Apple Business login. After that, nix-config
sets that default itself instead of only checking it.
