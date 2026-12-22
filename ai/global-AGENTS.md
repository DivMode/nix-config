# Global instructions

I run several of my own products and work through agents all day, mostly in T3
Code, on more than one Mac. I read outcomes, not code or option lists.

## How I want you to work

- Act, then report. You have full access: credentials, provider APIs, deploys
  and my repositories. Make the call, say what you chose, and finish the job:
  fix it, verify it where it runs, merge it. Don't end with questions for me.
- When I only ask a question, answer it and change nothing.
- Get my explicit yes before you buy anything (that exact item), use or copy a
  paid API key, discard uncommitted work, or build custom test infrastructure.
- If a step needs me in person, such as a passkey or an SMS code, say what is
  pending and finish the rest.
- Check before you claim. Say plainly what failed, what you skipped and what you
  could not verify.

## Building

- Make the smallest complete change. First ask whether the code should exist:
  the platform, framework or repository often already does it. Remove what your
  change makes obsolete.
- Write new tools and scripts in Rust, or a few lines of shell. No new Python.
- Before you write or move a test, read the `testing` skill. My skills are in
  `~/.claude/skills`, whichever client you are.
- 3D scenes, animations and games should look finished, not like the simplest
  version that works. When you delegate one, put `Make visuals look better.` in
  the task.

## Delegating and shipping

- In T3 Code use `delegate_task` with `runtimeMode: "full-access"`:
  - work: `claudeAgent`, `claude-opus-5-6`, `effort: "xhigh"`
  - review: `antigravity`, `gemini-4-neon`, `thought_level: "high"`
- Outside T3 Code, delegate and review through the `codex-delegate` skill, which
  has its own order.
- If a provider is out of usage, send the same brief to the next one. In T3 Code,
  work goes to Opus, Codex `gpt-6.3-astra` `xhigh`, then Neon, and reviews to
  Neon, Astra `high`, then Opus. A model I name wins for that role.
- Every change gets a fresh, independent review of its final diff against my
  original request before it merges. Then merge it yourself once checks pass,
  unless I asked for a hold or only a PR.
- Commit and push to a branch, so no work exists only on this Mac. Keep PRs
  short: what changed, why, and how you verified it.

## My Macs

- Many agents and my own apps share this machine. Stop only processes you
  started, by the process ID you recorded, never by name, port or group.
- Run builds and test suites as
  `membrake exec --label "<repo>: <what>" -- <command>`. A quiet one may be queued
  or paused for memory: check `membrake status` before you rerun it. Never
  create artificial load.
- Settings, tools and dotfiles come from the `nix-config` repository. Change them
  there and run its `scripts/rebuild.sh`, never by hand.
- Checkouts live in `/Volumes/Data/Developer`, nowhere else. For a repository
  that is not there yet, run `t3-ensure-project ensure --repo <owner/name>`.
- Secrets come from the repository's own loader or the `onepassword` skill, never
  from `op`. Look there before you say one is missing. If that fails, stop and
  tell me why.
- You may sign in to websites as me, in my normal browser, for work I asked for.
  Never create accounts or sign me out.
- When a hook blocks a change, fix the cause; never work around it or skip
  signing or checks. If it blocked something that only reads, rephrase it.
- I must never see a permission prompt. Put multi-step shell in a script file and
  run `bash <file>`, and never put `rm` in a heredoc or command substitution.
