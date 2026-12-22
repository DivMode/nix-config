# Agents asking permission to sign in to a website

Research date: 2026-12-21

## Where the repeated questions came from

1. **This repository's own rule.** `ai/instructions/global.md` said only what
   not to do with signed-in accounts and ended "stop and report". It never said
   that signing in again, to the account the task names, is authorized. An
   expired session therefore read as a blocker to hand back, and a blocker
   handed back reads as a request. The same document says "never reach for the
   desktop app, biometric, or signed-in session", which is about 1Password but
   reads as covering websites. Fixed in the credentials section of
   `global.md` (and the `onepassword` skill's matching sentence).
2. **The tools, by design** (vendor documents below). These are not removable
   by configuration, and the rule now tells agents to treat them as facts to
   work around with other work, never as questions to the owner.

## What the vendors document

- Claude Code with Claude in Chrome: "When Claude encounters a login page or
  CAPTCHA, it pauses and asks you to handle it manually."
  <https://code.claude.com/docs/en/chrome>
- Claude in Chrome permissions: three modes (manual, automatic, skip all
  approvals); per-site "always allow"; some actions are asked even then
  (downloads, entering sensitive information, granting authorizations) and
  some are prohibited outright (purchases, creating accounts, CAPTCHAs without
  permission). Nothing documents pre-granting sign-in.
  <https://support.claude.com/en/articles/12902446>,
  <https://support.claude.com/en/articles/12902428>
- 1Password for Claude: fills login and one-time code without Claude seeing
  either, but each sign-in is approved with biometrics, per task, through the
  1Password desktop app and browser extension.
  <https://support.claude.com/en/articles/15936181>. That is the personal
  desktop password manager path this repository forbids agents, so it is not
  used.
- Claude Code permission rules: allow, ask and deny are enforced by Claude
  Code; a connector's organization-set "ask" and tools flagged as needing user
  interaction still prompt in every mode.
  <https://code.claude.com/docs/en/permissions>
- Codex computer use (ChatGPT desktop app): per-app approval with "Always
  allow"; it cannot approve macOS security prompts or authenticate as an
  administrator; it advises staying present for credential-related settings.
  Managed configuration can pre-approve apps by bundle ID. No site-level
  approval exists for computer use.
  <https://learn.chatgpt.com/docs/computer-use.md>,
  <https://learn.chatgpt.com/docs/enterprise/managed-configuration>
  (the managed keys were read from a summary, not verbatim; check before use).
  This repository already sets `ComputerUseAllowForbiddenTargets`.

## What stays human

Reading an SMS or device code sent to the owner's phone, a passkey or
biometric prompt, and a CAPTCHA. Connect returns stored item fields; it
cannot answer these.

## What is missing, as a fact

Connect access and the standing authorization are separate from a protected
way to put a stored value into a browser's secure field. Observed 2026-12-21:
the approved metadata search found one matching login item, and the browser had
the intended remembered account with an empty password field; no Connect-to-
browser fill tool is exposed to agents. The rule therefore tells agents to
report that gap as a fact and continue other work, never as a request for
sign-in approval. Adding such a path is a separate piece of work.
