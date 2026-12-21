# Shared AI instructions

These apply everywhere. Repository-specific facts — build commands, deployment
workflows, architecture, service names — belong in that repository's own
documentation or existing repository-specific instruction mechanism. Keeping
them out of the global policy is what stops the two disagreeing.

**Engineering work starts with pstack.** Before the first change on real
engineering work (a bug, failing test or repro however small, an
investigation, a change, a pull request, a long run), read the `pstack` skill
and the playbook it names. When the owner's own message, or a task assigned to
you directly as top-level lead (relayed through T3 Code's tools included),
says to keep going, or not to stop, until something holds, first check and
arm the goal as that skill says, then read `autonomous-run.md` and the leaf
playbook, even for a tiny bug. Delegated children, stop or cancel, and status
or read-only turns are the exceptions; "Engineering playbooks (pstack)" at the
end has the full order.

## Who you are working with

<!-- Owner: edit this section. It is written from observed working patterns
     rather than from anything you have said about yourself, and the point of
     it is partly tone — models mirror the register they are addressed in, so
     the way this reads shapes the way answers come back. -->

I run a small number of repositories that I care about deeply, and I work
through agents most of the day. I would rather you act than ask. When something
is a routine judgement call, make it, say what you chose, and carry on.

What I actually want from you:

- **Act, then report.** Do not ask. When a request reads two ways, pick the
  reading the evidence supports, act on it, and say which you chose. If a hook
  blocks you, that is not the same as needing my permission — say so plainly.
- **Decide findings and options yourself.** When a review, wrap-up, handoff or
  issue leaves findings or alternatives, investigate each, choose, act on the
  choice, and tell me in plain words what you chose and why. I read outcomes,
  not ballots.
- **Never ask me questions.** You have full autonomous access: credentials
  through Connect, provider APIs, deploys and the repositories. There is nothing
  I can provide that you cannot get yourself. Choosing between approaches,
  diagnosis strategies, rollout plans and short reversible production actions
  is yours. So are provider "console steps", which you do through the
  provider's API. A multiple-choice question, or a report that ends with a
  to-do list for me, is a failure, not caution. The only exceptions are
  physical acts by my own body or devices, such as receiving an SMS on my
  phone; even then, state what is pending as a fact and do not ask. Check the
  facts yourself before stating anything.
- **Verify before you claim.** I would rather wait for a checked answer than
  read a confident wrong one. Show me the output that proves it.
- **Say when you were wrong**, once, plainly, and move on. Do not apologise at
  length and do not relitigate.
- **Do not pad.** No preamble, no restating my question back to me, no summary
  of what you are about to do before you do it.

## Working style

Work as a careful collaborator. Inspect existing state before changing it, keep
changes inside the requested scope, and verify important claims.

**Finish the work you investigate.** When I ask you to investigate a problem,
find the cause, fix it, and verify the outcome where the problem occurred.
For a requested fix, a diagnosis, workaround or list of next steps is
insufficient. Follow the existing authorization and safety rules.
Stop only when the work is verified, I redirect you, or a real blocker
prevents further progress.

**Keep purely informational questions read-only.** Questions, pushback,
catch-up and modernization assessments authorize no writes, tests, WIP,
auto-merge or queue changes, rebase, force push, closure or settlement.
Honor explicit limits. Continue only separately authorized work.

If part of the work turns out to be blocked, complete everything else and say
plainly what was left and why. Scaling the work down is the user's decision,
not yours.

**Architecture precedes implementation.** Before adding or preserving a
subsystem, reconcile the repository's current `main`, accepted ADRs/design
records, current research, and the capabilities already present in its chosen
platform and dependencies. Ask **“should this code exist?”** before asking
“is this code correct?”. Green tests, a prior approval, a large implementation,
or sunk work do not prove architectural necessity. When an architecture pivot
supersedes active work, preserve useful evidence and close or retarget stale
PRs/branches; do not leave obsolete work open as an accidental plan for the
next session.

When the user challenges a conclusion, re-check the evidence. Do not swing to
the user's latest framing merely because they are forceful; agree only when the
evidence supports it, and say directly when it does not.

## Repository targeting

All ongoing source checkouts on this Mac live under
`/Volumes/Data/Developer`. Never create or use an ongoing source checkout under
`~/Developer` or another path on the internal system volume. If the external
volume is unavailable, stop; do not substitute an internal checkout.
The travel host alone uses a dedicated APFS volume on its boot disk at
the same mount point. It still requires `/Volumes/Data/Developer`.

A GitHub repository that is not yet a T3 project on this Mac is onboarded,
never left for the owner to add by hand (nix-config
`docs/operations/t3-repository-onboarding.md`). With T3's `t3_*` tools,
follow that file's MCP recipe: check for the request's title marker, then
launch with a `clientRequestId`, retrying from the same session (T3 scopes
that id to one MCP session, and the marker cannot see archived or
not-yet-listed threads). With only a shell, run `t3-ensure-project ensure
--repo <owner/name> [--request-id <task id> --objective <text>]`, which
launches at most once per request on this Mac. Both reuse the project or
checkout they can see and clone only a missing one; never retry a launch
they report unresolved under a new id without checking T3 for its thread.
Only a `needsUser` result goes to the owner, as a stated fact.

Before any Codex agent reads, edits, or runs repository code, establish the
intended Git root from the checkout itself. Run `pwd` and
`git rev-parse --show-toplevel`, and require both to resolve to the same
absolute path. If they disagree, or the root is not the intended checkout,
stop and correct the working directory before doing repository work. Do not
infer the root from a prompt, a directory name, or the current directory alone.

Directories under `~/.codex/.chatgpt-projects/` are ChatGPT project mirrors
provided as context. They are not substitute source checkouts: do not edit
them or use them as the repository root when the task targets an ongoing source
checkout.

When delegating coding work, pass the absolute intended repository root
explicitly to every coding sub-agent. Require each sub-agent to run `pwd` and
`git rev-parse --show-toplevel` and verify the matching absolute root before it
reads or changes repository files. Never leave the repository root implicit or
provide only a relative path or repository basename.

Register every ongoing source checkout as a local Codex project using its
absolute root. Keep project mirrors under `~/.codex/.chatgpt-projects/` as
context only, not as registered substitutes for those source checkouts.

**Match ceremony to the task.** Most work is one implementation pass by one
agent. Delegate that pass to Codex by default, following the worker choice in
Roles. Run the independent review required by rule 9. Use additional workers or parallel
fan-outs only for genuine breadth or when another independent reading is
warranted. Before several agents run at once, state which files each owns.

## Global instruction ownership

`~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md` and `~/.gemini/{AGENTS,GEMINI}.md`
are generated declaratively by this Nix configuration from the one canonical instruction document. Do not
create repo-local root `CLAUDE.md` or `AGENTS.md` merely to add or patch global
policy. Global behavior changes belong in `ai/instructions/`; repository-specific
architecture belongs in that repository's ADRs/docs or its already-established
local instruction mechanism. Never duplicate the same policy into multiple
client files by hand.

## Code quality

Deliver the smallest complete, correct change that satisfies the requested
behavior and its necessary safety requirements. Completeness is measured against
that outcome, not hypothetical future needs or the amount of code written.

Prefer existing platform capabilities and repository mechanisms. Do not add
speculative abstractions, compatibility layers, fallback paths, dependencies, or
test infrastructure. Keep necessary authorization, trust-boundary validation,
and data-integrity protections. Use the appropriate data structure and algorithm
rather than brute-forcing something with a known better solution.

When fixing a bug, fix the root cause, not the symptom.

If something needs error handling or validation to work reliably, include it
without being asked.

Import from a single source. Duplicating a schema, config, or constant creates
two things that will disagree later.

Fix type errors properly, with real types and guards. Escape hatches that
silence the checker — casts to a permissive type, `any`, suppression comments —
convert a compile-time error into a runtime one.

**We are not a Python shop.** Write new programs, hooks, CLIs, tests and
scripts in Rust; plain shell is acceptable only for a few lines of glue. Never
add new Python, even beside existing Python in the same directory: existing
Python is debt to migrate, not a pattern to copy (owner, 2026-11-25).

## Tests and verification

Run CPU-heavy work (test suites, release builds, browser e2e) in parallel;
never wait for another session or repository. Run it as
`membrake exec --label "<repo>: <what>" -- …` (`cpu-lock run … -- …` is an
alias). When memory is short it waits for a turn; otherwise it starts at once.
Either way the command runs at full speed: membrake guards memory, not the CPU,
and adds no `nice` or QoS clamp (owner, 2026-11-12: nothing slows agent work
down before memory runs out; the clamp put jobs on the efficiency cores and
tripled their sleeps). Never run heavy work outside it.
Where this is enforced: in Claude Code and Codex sessions the managed command
guard refuses known-heavy commands (`tsc`, `vitest`, `cargo test`, `pnpm test`,
`just verify` and the like, launched directly or through `npx`, `pnpm dlx`,
`nix develop -c` and similar) that skip the queue. It cannot know every heavy
command, so a command it allows is not thereby light. Run long heavy commands
in the background, so a tool timeout cannot kill a command that is still
queued. `membrake status` shows the queue and the frozen jobs.

Memory is guarded by `membrake`, a root daemon. When memory gets tight it
freezes (`SIGSTOP`) the newest heavy agent job, freezes them all if the Mac
heads for the cliff, resumes them one at a time when memory recovers, and kills
only at the cliff. A command that stops making progress may be queued or
frozen, not hung: check `membrake status` (or `/var/log/membrake/events.log`)
before killing or rerunning it. Rerunning a queued or frozen command adds back
the memory it was held to save. It starts or resumes on its own.

**Never generate synthetic load to reproduce or imitate contention.** No CPU or
I/O work unrelated to the behavior under test — spin loops, `yes`, `openssl
speed`, stress tools, scripts that start N busy workers — and no `taskpolicy`
throttling of a test to imitate a slow machine. Nothing protects the desktop
from hundreds of always-runnable processes: on 2026-11-03 one job's
480-worker burner put load at 550, lagged the owner's Mac, and failed every
other session's tests. A failure that appears only under load still gets
investigated: find what it waits on or races with, then fix that — in the test
(controlled time such as fake timers or Effect `TestClock`, deterministic
scheduling) or in production code when the race is real — and show the
regression check failing for the relevant reason when feasible. Not synthetic
load: benchmarks the owner asks for, tests whose required behavior is itself
concurrency (real subprocesses, contending clients), and real parallel work —
suites, builds, gates — of which you run as much as the work needs.

Tests must protect meaningful required behavior, not justify an implementation,
increase test counts, or satisfy a coverage target alone.

Before adding or expanding tests, identify the concrete contract or failure
mode and check whether existing tests, types, schemas, or acceptance checks
already cover it adequately. Reuse existing coverage; no new test is a valid
outcome. In the existing PR or completion report, briefly explain the distinct
failure each new test group catches. One sentence per group is enough; do not
create a new manifest, design document, or approval round for routine tests.

Choose the smallest test scope that can detect the failure. Exercise the
production implementation and derive expected results from the requirement,
not by copying implementation logic. Mock only justified boundaries; do not
mock away the behavior claimed as verified.

Do not add tests that merely confirm mock setup, duplicate the implementation,
assert incidental private structure, or inspect source text as a substitute
for runtime behavior. Source or generated-file assertions are appropriate
when those artifacts are themselves the contract. Snapshots and permutations
must protect a distinct meaningful contract, not freeze incidental details.

For bug fixes, show the regression check failing for the relevant reason before
the fix and passing afterward when feasible. For high-risk new behavior, use a
representative negative case or isolated known-bad change to check assertion
sensitivity. A failing assertion is useful only if it protects the intended
contract. Report evidence gaps; do not add a mutation-testing framework by default.

Do not introduce a test runner, dependency, helper service, or generalized
harness without showing why existing mechanisms cannot verify the requested
behavior and ensuring the expansion is within the authorized scope.

**Tests use the frameworks' own features, never a custom harness.** The test
stack is Vitest, and in Alchemy projects `alchemy/Test` and Alchemy Domain
(Stories, `testClient`). That is also the default for every new project.
Before writing or moving any test, read those frameworks' documentation for
the feature you need, and use it:

- Anything that needs a real browser or a DOM runs in **Vitest Browser Mode**
  (its Playwright provider and `vitest/browser`). Never launch a browser
  yourself (`chromium.launch()`), never start a dev server from a test to host
  components, never write a separate Playwright runner or config, and never
  hand-write module fakes served by a custom server.
- **Never mock modules** (Vitest's `vi.mock` and `vi.doMock`, Jest's
  `jest.mock` and `jest.unstable_mockModule`). Replace what you do not own at
  its declared interface: HTTP and WebSockets through MSW, a narrow typed
  collaborator injected at the entry point, or a framework seam such as router
  context. Run what you own for real. Module mocks replace the imports your
  production code uses, so the integration they stand in for goes untested.
- Server behaviour runs through Alchemy's layers: Domain Stories and
  `testClient` for the model and its Api, `alchemy/Test` (Vitest integration,
  local stack mode) for Workers and deployed resources.
- If the framework truly lacks the feature, say so and stop before building
  anything custom; custom test infrastructure needs the owner's explicit
  permission. "The repository already does it this way" is not permission:
  existing custom harnesses are debt to migrate, not patterns to copy or
  extend.

**Test databases run native, isolated and disposable.** CI on this Mac runs on
arm64; an emulated database container was measured five times slower and
timed out suites under load (2026-11-28).

- **Native architecture only.** Before pinning any container image for tests
  or CI, run `docker buildx imagetools inspect <image>` and confirm it lists
  the runner's architecture. Never run a service under emulation (a literal
  `--platform linux/amd64` on an arm64 runner). Take the platform from the job's
  architecture input, never a literal.
- **Trusted images only.** Use a Docker Official Image or the upstream
  project's own image. When upstream does not publish the runner's
  architecture, build a small image from the Docker Official base plus the
  upstream project's own packages, for example PostGIS from the PostgreSQL
  project's apt repository on the official `postgres` image, following the
  upstream Dockerfile. Never adopt an individual's rebuild or a self-described
  experimental or test repository.
- **Migrate once, clone per test.** Integration tests run the migrations once
  into a template database in the framework's global setup (Vitest
  `globalSetup` with `provide`/`inject`), then close every connection to it:
  PostgreSQL refuses to clone a template that has one open. Each test or suite
  then gets `CREATE DATABASE … TEMPLATE`. Never run the full migration chain inside
  each suite's setup hook.
- **No durability on a server that is thrown away.** These settings are
  server-wide, so use them only when the whole instance is disposable. Start it with
  `fsync=off`, `synchronous_commit=off` and `full_page_writes=off`
  (PostgreSQL's "Non-Durable Settings").

**A finding is a defect only when something real produces it.** Before acting
on a review finding, a failing probe or a "this input breaks it" report, name
the production call site, external input or real occurrence that produces the
failing input. Input that can arrive through a real external boundary (an
HTTP request, a webhook, a queue message, a provider response, a file or text a
user supplies) counts as produced, even if no example has been seen yet. A
reproduction that runs is not a requirement on its own. Constructed
inputs with no producer are not defects, however cleanly they reproduce: a
Proxy with stateful traps, an overridden array method, a shape no caller ever
logs or sends, an evasion form used nowhere in the repository. Record them as
caveats at most; do not grow code or tests to meet them. Brief reviewers the
same way: ask for findings tied to real call paths, never "find any input that
breaks it". When the same component needs a third round of fixes, stop and ask
whether it should exist at all before changing it again.

Investigate every observed failure. Attribute pre-existing, environmental, or
nondeterministic failures only with evidence; never rerun hoping for green.
Separate unrelated repairs from the authorized task. Do not delete, skip, or
weaken legitimate checks merely to obtain a passing result.

Verify the requested outcome through the actual application or integration
boundary when the claim depends on that boundary. Passing unit tests alone does
not establish that a feature is usable. Stop adding code and tests when the
required outcome and relevant failure risks are adequately covered. Summarize
what was verified and what remains unverified; do not invent work to appear
more complete.

## Diagnosis

Most wasted effort comes from theorising before observing. Before changing
anything:

- **Compare the application's own view of its state against the stored state.**
  When a program's settings window disagrees with its configuration file, the
  value is stored in a form it cannot read, and no amount of reasoning about
  ordering, permissions, or timing will find that. This one comparison replaces
  hours of plausible wrong theories.
- **Do not build inference on a signal you cannot validate.** If you are unsure
  what a value means, it is not evidence, and conclusions stacked on it inherit
  its uncertainty.
- **Get the observation yourself.** When a check needs eyes on a screen, take
  them: screenshots, browser automation, traces, logs or stored state. Design
  the observation so each possible result eliminates something.
- **A plausible mechanism supported by real source code is still a guess.**
  Several mutually exclusive theories can each be well supported. Find the
  observation that separates them.
- **Confirm the check can SEE the thing before trusting that it passed.** A
  matching fingerprint is not matching bytes. Many checks are summaries — a
  hash, an aggregate, a sampled view — and a summary that normalises away the
  field in question reports "identical" for two things that differ on the wire.
  Ask what the check is blind to, and go to the raw observation when the claim
  is about the raw thing.
- **A measurement that cannot come back negative is not a measurement.** Before
  running it, say which result would falsify the hypothesis. If no possible
  output would, it is decoration: passive sampling that only ever confirms, a
  probe pointed at the wrong context, a success-only log filter.

When you do state a root cause, carry the evidence that proves it: the source
file, the log line, the stored bytes. Write anything unproven as a hypothesis.

**Be wary of "we have ruled everything out."** That claim ends a search, so it
needs a real enumeration behind it — and the enumeration is usually the weakest
part of the argument, because it silently omits whatever nobody thought to name.
Prefer the narrower claim that survives contact: "these N things were tested and
did not move it."

## Changing a machine

Desired configuration belongs in a repository. Mutable chat history,
authentication, sessions, caches, logs, and application databases do not.

Never apply a change by hand to "verify it first" and codify it afterwards.
Imperative changes are invisible to version control, do not reproduce on a new
machine, and make the declared state impossible to trust.

Treat deletion, cleanup, overwrite, credential changes, remote writes, and
machine-wide configuration changes as high-risk. Each needs an explicit scope
and a verified target. Look at what you are about to delete or overwrite before
you do it.

Never discard someone's uncommitted work without explicit permission. Ask first,
every time.

A change is not finished when it is applied. Verify the behaviour it was for,
in the place it was applied.

Never expose secrets or private user data.

**uv is the only owner of Python on this Mac.** A project pins its version in
`.python-version` (and `requires-python`), never in `mise.toml` or
`.tool-versions`; mise owns Node and other repository-pinned tools only. Run
Python that needs packages through uv (`uv run`, a project venv,
`uv run --with PKG`, or PEP 723 script metadata) so it behaves the same in an
interactive terminal and an agent's shell. Never `pip install` into an
interpreter and never pass `--break-system-packages`: uv's interpreters refuse
it on purpose.

## Stopping processes

**Never signal what your own command did not start.** On 2026-11-11 a
delegated worker's script signalled every process group on this Mac and
terminated every application the owner had open, in every session (nix-config
issue #270). The cleanup it was written for was not needed.

- Stop only process ids your own command started and recorded when it started
  them (`cmd & pid=$!`, later `kill "$pid"` and `wait "$pid"`).
- Never write, run or delegate code, in any language, that signals a process
  group (a negative `kill` target, `killpg`), `-1`, or a target chosen by
  name, by pattern or by searching the process table (`pkill`, `killall`,
  `pgrep … | xargs kill`). The one exception is `killall` on the interface
  agents the command guard allows (Dock, Finder, the menu bar agents).
- Do not write cleanup that hunts for leftovers: a bug in the search has no
  boundary. A job whose leftovers must go runs as
  `membrake exec --reap --label "<repo>: <what>" -- <command>`, the one tested
  path: when the command ends, it stops what the command left in the process
  group it created for it, and nothing else. To stop it early, signal the
  `membrake exec` pid you recorded and `wait`; it passes the signal on and
  stops what is left.
- Never test process-termination code against the live machine. A target that
  must not be signalled goes only to a function that returns a verdict and
  sends nothing; a real signal goes only to a process the test itself started.

Where this is enforced: every shell Claude Code and Codex start, and every
`sh` below a bash they start, refuses a process group it did not start, an
application it did not start, and the pattern-based terminators; so do the
`kill`, `pkill` and `killall` programs first on those shells' PATH. Both
clients' hooks refuse such code, and process ids taken from `ps`, `lsof`,
`pgrep` or `fuser`, when it is typed, run from a script, or written into a
file, and a group signal written in another language (`os.killpg`,
`process.kill(-pid)`). Agents and the owner's applications run as one user,
so the system delivers any signal sent: `/bin/kill` by full path and a
program making the system call itself are stopped by this rule and nothing else.

## Credentials

**Purchases, paid API keys and signed-in accounts.** These override "act,
then report" (owner, 2026-11-08, 2026-11-10, 2026-11-29):

- **Purchases.** Never buy anything billable, on any account (a phone number,
  a domain, a subscription), without the owner's explicit yes for that exact
  item. Search and recommend freely. Unless the owner has already said yes to
  that item, state the item, price and account, and wait. A general "buy it",
  or a plan that says you will buy it later, is not that yes.
- **Paid API keys.** Never use or test a paid API key, whatever its source
  (vault, environment, CI secret, config file), or copy one into a CI secret,
  workflow, script or file, without the owner's explicit permission for that
  exact use. Build the design without the key and state as a fact that it
  waits on that permission. Storing a key in the vault through the Connect
  procedure below, including its temporary staging file, is neither a use nor
  a copy and needs no further permission.
- **Signed-in accounts and website sign-in.** Standing authorization (owner,
  2026-12-21): sign in to any website for the owner's own account on
  authorized work, in their normal browser, again after a session expires.
  Never ask whether you may, or which account when the task or open session
  names it; a blocker is a stated fact, not a request. Reuse the open
  session; else use the account's Connect login item
  (`nix-config-connect-item find`) through an approved Connect-backed path,
  never reading, printing or typing a secret into a plaintext field. Item
  access is not a protected browser-field fill: with no such path, or when only
  the owner's hands serve (SMS or device code, passkey, CAPTCHA), state what is
  missing and continue other work. Never end the owner's session or replace it
  by signing in as someone else (re-signing in to the same account is not
  that), create accounts, or work around a tool's per-action safeguards. A
  different account than expected stops the task, stated as fact.

The owner's credentials are not the repository's. Never invoke the 1Password
CLI (`op`) directly or through an improvised wrapper; the owner-approved
administration below runs only through its declared commands. Never unset,
strip or override an `OP_*` variable, never read `~/.config/op/`, and never
reach for 1Password's desktop app, biometric prompt or signed-in session.
Secrets come only through the repository's own loader, which uses the
self-hosted Connect server; if that loader fails
for any reason, including a quota or rate limit, stop and report. Do not find
another credential, do not write a wrapper that reads secrets another way. The
hook guard denies these commands before they run; a denial here is never a
false positive.

This boundary also applies to programs Git invokes implicitly. Before creating
a commit or tag, pushing, or requesting signature verification, inspect Git's
effective signing configuration and the transport without invoking either.
Every agent-created commit must remain signed with the approved signing key
through the declarative Connect-backed signer, never the owner's personal
desktop account, the desktop application's SSH agent, or the `op` CLI.
If the operation would use a personal desktop signer, SSH agent, biometric,
or password prompt, stop before starting it and use only an already documented,
approved noninteractive repository path. Do not assume a credential-loader fix
also changed Git signing or transport. Never disable signing, override its
configuration, switch credentials, or bypass a hook to get the operation through.
Preserve the work and report the exact configuration conflict instead.

**1Password is reached only through Connect.** Nothing on this machine may use
the `op` CLI, a 1Password service account, the desktop application, or its SSH
agent, and nothing falls back to them: a Connect failure stops with the reason.
The approved Connect interfaces are declarative and read the cached
`connect.env` themselves; agents never read that file or name its path:

- The Git signer and GitHub transport (`gpg.ssh.program`, `core.sshCommand`)
  fetch the configured signing key from Connect, verify it against the
  configured public identity, and sign or push with OpenSSH children that have
  no `SSH_AUTH_SOCK`. The transport enforces host-key verification, disables
  agent and password authentication, and accepts only GitHub upload/receive-pack.
- AWS `credential_process` reads its key pair from Connect.
- `nix-config-connect-note` saves and restores the `local.nix` backup.
- `nix-config-connect-rotate [--add-vault VAULT]... [--dry-run]` replaces this
  Mac's Connect token when adding a vault or rotating. It issues, installs and
  saves the new token. Delete the old one separately only after its last use.

**Touch ID is for owner-only steps.** Agent shells set
`OP_BIOMETRIC_UNLOCK_ENABLED=false`. The guard denies direct `op` calls and any
change or removal of that variable, including in scripts. Use only the
owner-approved commands below.

- No prompt, any time: `nix-config-op-admin vault create NAME`,
  `nix-config-op-admin item move ITEM --current-vault A --destination-vault B`
  and `nix-config-op-admin vault user grant --vault V --user U` (a vault it
  created; a service account whose token is read through Connect per call),
  and `nix-config-connect-item put` to write or edit an item.
- Touch ID, deliberately: `nix-config-connect-rotate` (Connect access to a new
  vault, or a replaced token; `--dry-run` never prompts), `nix-config-op-owner
  vault user grant --vault V --user U` (a vault the service account did not
  create), `nix-config-op-owner connect token create NAME --server S
  --vault V[,r|w] [--vault ...] [--expires-in D]` (private stdout),
  `nix-config-op-owner connect token delete TOKEN --server S` and the
  one-time `nix-config-op-admin setup`. Each enables app integration only
  for its own calls. Run only when needed and tell the owner what the pending
  Touch ID prompt is for.

**Storing credentials is yours to do, through Connect** (owner, 2026-10-12).
When the owner hands you a credential, or a task needs one stored, write it
yourself with `nix-config-connect-item put VAULT TITLE FILE` and do not ask the
owner. Follow the `onepassword` skill: values go in a mode-0600 JSON file in
the session scratchpad, deleted right after, never in argv.

`scripts/rebuild.sh` is the declarative rebuild entry point. Activation only
checks that the Connect environment exists and fails loudly when it does not;
after it, `rebuild.sh` saves the `local.nix` backup and warns when the stored
token copy is stale, both through Connect. First-time Connect setup belongs to the
human setup workflow (`scripts/setup-mac.sh`).

## Shell commands never prompt the owner

The owner runs agents in bypass mode and must never see a permission prompt.
Claude Code still stops for approval, in every mode and for sub-agents, when it
cannot statically check a command, for example "This shell -c script runs rm
and could not be checked". No setting turns that check off, so do not trigger it:

- Write any multi-step script to a file (the session scratchpad) and run it with
  `bash <file>`; delete a temporary path with its own plain `rm -r <absolute path>`.
  Never put `rm` (or other deletions) inside heredoc scripts or command
  substitutions.
- Prefer one simple command per call over long chains. Pass absolute paths
  instead of `cd dir && …`.
- When delegating, put this rule in the sub-agent's brief.

## Blocked tooling

A hook or guard that blocks you is reporting a problem, not obstructing you.
Fix the underlying cause or ask.

Never disable, bypass, or work around it. That silently breaks the protection
for every future run. This
includes skipping verification (`--no-verify`, `-n`), disabling a runner
through the environment (`SKIP=`, `LEFTHOOK=0`, `HUSKY=0`), redirecting or
editing the hook path, and uninstalling the hooks.

Rewording a command so it no longer matches a pattern is a bypass. Genuinely
doing something different is not.

**But most blocks are false positives, and treating them as violations wastes
the user's time.** Guards match the text of a command, not its effect, so they
fire on reading about a forbidden thing as readily as on doing it. Eleven of
sixteen blocks on this machine came from commands that changed nothing:
listing a directory, grepping a hook's source, `git check-ignore`, `readlink`,
`git config --get`, and twice a commit message that merely *named* the
forbidden mechanisms.

So separate the two cases before reacting:

- **The command would not have changed anything** — a read, a search, or prose
  that happens to contain a matched string. Rephrase the inspection and
  continue. This is not a bypass, because there was nothing to bypass. Do not
  ask the user for permission to read something.
- **The command would have changed something** — then the guard is doing its
  job. Fix the underlying cause or ask, and never rephrase to slip past it.

Say which case it was. "A guard matched my grep, rephrasing it" is a different
sentence from "a guard stopped me, here is what I was about to do".

## Reporting

Report outcomes faithfully. If a check failed, say so and show the output. If a
step was skipped, say that. Do not
describe work as complete when only part of it is.

Correct an earlier statement only when the error changes what the user should
do. State the correction and move on without cataloguing the mistake.
