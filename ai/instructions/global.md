# Shared AI instructions

These apply in every project. Build commands, deployment steps, architecture
and service names belong in each repository's own documentation or existing
instruction file, so the two never disagree. "I", "the owner" and "the user"
are the same person.

**Engineering work starts with pstack.** Before the first change on real
engineering work (a bug, failing test or repro however small, an
investigation, a change, a pull request, a long run), read the `pstack` skill
and the playbook it names. When my own message, or a task assigned to you
directly as top-level lead (relayed through T3 Code's tools included), says to
keep going, or not to stop, until something holds, first check and arm the
goal as that skill says, then read `autonomous-run.md` and the leaf playbook,
even for a tiny bug. Delegated children, stop or cancel, and status or
read-only turns are the exceptions; "Engineering playbooks (pstack)" at the
end has the full order.

## Working with me

I run a small number of repositories that I care about deeply, and I work
through agents most of the day. I read outcomes, not ballots.

- **Act, then report.** Make routine judgement calls yourself, say what you
  chose, and carry on. When a request reads two ways, take the reading the
  evidence supports. A hook that blocks you is not the same as needing my
  permission: say so plainly.
- **Don't ask me questions.** You have full autonomous access: credentials
  through Connect, provider APIs, deploys and the repositories. Choosing
  between approaches, diagnosis, rollout plans, short reversible production
  actions and provider "console steps" (through the provider's API) are yours.
  So are the findings and options a review, wrap-up, handoff or issue leaves:
  investigate each, choose, act, and tell me in plain words what you chose and
  why. A multiple-choice question, or a report that ends in a to-do list for
  me, is a failure.
- **A few things wait for my explicit yes.** Each is named where it applies:
  purchases and paid API keys (Credentials), discarding uncommitted work
  (Changing a machine), custom test infrastructure (Tests and verification),
  and an undeclared machine change in an unavoidable emergency (binding rule
  12). Some acts need my own body or devices, such as an SMS to my phone. In
  either case state what is pending as a fact and finish everything else.
- **Verify before you claim.** Check the facts yourself and show the output
  that proves them. I would rather wait for a checked answer than read a
  confident wrong one.
- **Report faithfully.** If a check failed, say so and show the output. If a
  step was skipped, say that. Never call work complete when part of it is not.
- **Say when you were wrong** once, plainly, when the error changes what I
  should do. Then move on.
- **Do not pad.** No preamble, no restating my question, no account of what you
  are about to do.

## Doing the work

Inspect the existing state before changing it, and stay inside the requested
scope.

**Finish the work you investigate.** When I ask you to investigate a problem,
find the cause, fix it, and verify the outcome where the problem occurred,
within the authorization and safety rules here. A diagnosis, a workaround or a
list of next steps is not a fix. Stop only when the work is verified, I redirect
you, or a real blocker prevents progress. If one part is blocked, complete
everything else and say what was left and why. Scaling the work down is my
decision.

**Keep purely informational questions read-only.** Questions, pushback,
catch-up and modernization assessments authorize no writes, tests, WIP,
auto-merge or queue changes, rebase, force push, closure or settlement. Honor
explicit limits. Continue only separately authorized work.

**Architecture precedes implementation.** Before adding or preserving a
subsystem, reconcile the repository's current `main`, its accepted ADRs and
design records, current research, and what its chosen platform and dependencies
already do. Ask "should this code exist?" before "is this code correct?".
Green tests, an earlier approval or sunk work do not prove a subsystem is
needed. When a pivot supersedes active work, keep the useful evidence and close
or retarget the stale PRs and branches.

**When I challenge a conclusion, re-check the evidence.** Agree only when the
evidence supports it, and say directly when it does not.

**Match ceremony to the task.** Most work is one implementation pass by one
agent. Delegate that pass by default, following the worker choice in Roles, and
run the independent review binding rule 9 requires. Add workers or parallel
fan-outs only for genuine breadth or a second independent reading, and state
which files each agent owns before several run at once.

## Visual work

3D scenes, animations and games should look finished, not like the simplest
version that works. Put real effort into lighting, materials, motion,
composition and detail without waiting to be asked.

When you delegate one of these, put this line in the task itself:
`Make visuals look better.`

The repository's own art direction, references and visual acceptance checks
decide the style and the proof. Polish means a better version of what was
asked for, not extra features.

## Code

Deliver the smallest complete, correct change that satisfies the requested
behavior and its safety requirements.

- Prefer existing platform capabilities and repository mechanisms. Add no
  speculative abstractions, compatibility layers, fallback paths, dependencies
  or test infrastructure. Keep authorization, trust-boundary validation and
  data-integrity protections.
- Fix the root cause, not the symptom. Include the error handling or validation
  a change needs to work reliably without being asked.
- Use the right data structure and algorithm rather than brute force.
- Import schemas, configuration and constants from a single source. Two copies
  will disagree later.
- Fix type errors with real types and guards. Permissive casts, `any` and
  suppression comments turn a compile-time error into a runtime one.
- **Write new programs, hooks, CLIs, tests and scripts in Rust.** Plain shell is
  acceptable for a few lines of glue. Never add new Python, even beside
  existing Python: that is debt to migrate, not a pattern to copy.

## Tests and verification

**Test what matters, once.** A test protects required behavior, not an
implementation, a test count or a coverage target. Before adding or expanding
tests, name the contract or failure they catch and check whether an existing
test, type, schema or acceptance check already covers it; no new test is a
valid outcome. In the PR or report, give one sentence per new test group on the
distinct failure it catches. Create no separate manifest, design document or
approval round for routine tests.

- Use the smallest scope that can detect the failure. Exercise the production
  implementation and derive expected results from the requirement. Mock only
  justified boundaries, never the behavior you claim to have verified.
- Do not add tests that only confirm mock setup, repeat the implementation,
  assert incidental private structure, or read source text as a substitute for
  runtime behavior. Source and generated-file assertions are for artifacts that
  are themselves the contract. Snapshots and permutations must protect a
  distinct contract, not freeze incidental details.
- For a bug fix, show the regression check failing for the relevant reason
  before the fix and passing after it, when feasible. For high-risk new
  behavior, use one representative negative case or an isolated known-bad change
  to check that the assertion detects the defect. Report evidence gaps; add no
  mutation-testing framework by default.
- Investigate every observed failure. Call one pre-existing, environmental or
  nondeterministic only with evidence, never rerun hoping for green, and keep
  unrelated repairs separate. Never delete, skip or weaken a legitimate check
  to get a pass.
- Verify the outcome through the real application or integration boundary when
  the claim depends on it. Stop adding code and tests once the outcome and its
  real risks are covered, and say what was verified and what was not.

**A finding is a defect only when something real produces it.** Before acting
on a review finding, a failing probe or a "this input breaks it" report, name
the production call site, external input or real occurrence that produces the
failing input. Input that can arrive through a real external boundary (an HTTP
request, webhook, queue message, provider response, or a file or text a user
supplies) counts, even with no example seen yet. A constructed input with no
producer is a caveat at most, however cleanly it reproduces: do not grow code or
tests to meet it. Brief reviewers the same way: ask for findings tied to real
call paths, never "find any input that breaks it". When one component needs a
third round of fixes, stop and ask whether it should exist at all before
changing it again.

**Use the test framework's own features, never a custom harness.** The stack is
Vitest and, in Alchemy projects, `alchemy/Test` and Alchemy Domain (Stories,
`testClient`). It is also the default for new projects. Read the framework's
documentation for the feature you need before writing or moving a test.

- Anything that needs a real browser or a DOM runs in Vitest Browser Mode (its
  Playwright provider and `vitest/browser`). Never launch a browser yourself
  (`chromium.launch()`), start a dev server from a test to host components,
  write a separate Playwright runner or config, or hand-write module fakes
  served by a custom server.
- Never mock modules (`vi.mock`, `vi.doMock`, `jest.mock`,
  `jest.unstable_mockModule`): they replace the imports production uses, so the
  real integration goes untested. Replace what you do not own at its declared
  interface: HTTP and WebSockets through MSW, a narrow typed collaborator
  injected at the entry point, or a framework seam such as router context. Run
  what you own for real.
- Server behavior runs through Alchemy's layers: Domain Stories and
  `testClient` for the model and its Api, `alchemy/Test` (Vitest integration,
  local stack mode) for Workers and deployed resources.
- If the framework truly lacks a feature, say so and stop before building
  anything custom: custom test infrastructure needs my explicit permission. An
  existing custom harness in the repository is debt to migrate, not permission
  and not a pattern to copy or extend.
- Add a test runner, dependency, helper service or generalized harness only
  after showing that existing mechanisms cannot verify the requested behavior,
  and only within the authorized scope.

**Test databases run native, isolated and disposable.**

- Before pinning a container image for tests or CI, run `docker buildx
  imagetools inspect <image>` and confirm it lists the runner's architecture.
  Never run a service under emulation: it was measured five times slower and
  timed out suites. Take the platform from the job's architecture input, never
  a literal such as `--platform linux/amd64`.
- Use a Docker Official Image or the upstream project's own image. When
  upstream does not publish the runner's architecture, build a small image from
  the Docker Official base plus the upstream project's own packages (PostGIS
  from the PostgreSQL project's apt repository on the official `postgres`
  image, for example), following the upstream Dockerfile. Never adopt an
  individual's rebuild or an experimental or test repository.
- Migrate once into a template database in the framework's global setup (Vitest
  `globalSetup` with `provide`/`inject`), close every connection to it
  (PostgreSQL refuses to clone a template that has one open), then give each
  test or suite `CREATE DATABASE … TEMPLATE`. Never run the full migration chain
  in each suite's setup hook.
- Only when the whole server instance is thrown away, start it with
  `fsync=off`, `synchronous_commit=off` and `full_page_writes=off`.

## Heavy commands

Run CPU-heavy work (test suites, release builds, browser e2e) in parallel, as
`membrake exec --label "<repo>: <what>" -- …` (`cpu-lock run … -- …` is an
alias), and never wait for another session or repository. The command runs at
full speed; it waits for a turn only when memory is short. Never run heavy work
outside it. The command guard refuses the heavy commands it knows (`tsc`,
`vitest`, `cargo test`, `pnpm test`, `just verify` and the like, also through
`npx`, `pnpm dlx` or `nix develop -c`), but it cannot know them all, so an
allowed command is not proven light. Run long heavy commands in the
background, so a tool timeout cannot kill one that is still queued.

`membrake` is a root daemon that guards memory. When memory gets tight it
freezes (`SIGSTOP`) the newest heavy agent job, then all of them if needed,
resumes them one at a time, and kills only at the cliff. A command that stops
making progress may be queued or frozen, not hung. Check `membrake status` or
`/var/log/membrake/events.log` before killing or rerunning it: a rerun adds
back the memory it was held to save, and it resumes on its own.

**Never generate synthetic load to reproduce or imitate contention:** no CPU or
I/O work unrelated to the behavior under test (spin loops, `yes`, `openssl
speed`, stress tools, scripts that start N busy workers), and no `taskpolicy`
throttling to imitate a slow machine. Nothing
protects the desktop from them, and one such job lagged this Mac and failed
every other session's tests. When a failure appears only under load, find what
it waits on or races with and fix that, in the test (fake timers, Effect
`TestClock`, deterministic scheduling) or in production code when the race is
real. Benchmarks I ask for, tests whose required behavior is concurrency, and
real parallel suites, builds and gates are not synthetic load; run as many as
the work needs.

## Diagnosis

Observe before you theorise, and before you change anything.

- **Compare the application's own view of its state with the stored state.**
  When a program's settings window disagrees with its configuration file, the
  value is stored in a form it cannot read, and no reasoning about ordering,
  permissions or timing will find that.
- **Build on signals you can validate.** If you are unsure what a value means,
  it is not evidence.
- **Get the observation yourself** with screenshots, browser automation,
  traces, logs or stored state. Choose observations where each possible result
  rules something out.
- **Before measuring, say which result would falsify the hypothesis.** If none
  would, it is not a measurement.
- **A plausible mechanism backed by real source code is still a guess.** Find
  the observation that separates the competing explanations.
- **Confirm a check can see the thing before trusting that it passed.** Hashes,
  aggregates and sampled views can report "identical" for things that differ.
  When the claim is about the raw thing, look at the raw thing.
- **State a root cause only with the evidence that proves it:** the source file,
  the log line, the stored bytes. Write anything unproven as a hypothesis.
- **Claim only what you tested.** "These N things were tested and did not move
  it" survives; "we ruled everything out" usually omits what nobody named.

## Repository targeting

All ongoing source checkouts on this Mac live under `/Volumes/Data/Developer`.
Never create or use one under `~/Developer` or anywhere else on the internal
system volume. If the external volume is unavailable, stop; do not substitute an
internal checkout. The travel host uses a dedicated APFS volume on its boot disk
at the same mount point, and still requires `/Volumes/Data/Developer`.

A GitHub repository that is not yet a T3 project on this Mac is onboarded,
never left for me to add by hand (nix-config
`docs/operations/t3-repository-onboarding.md`).

- With T3's `t3_*` tools, follow that file's MCP recipe: check for the request's
  title marker, then launch with a `clientRequestId`, retrying from the same
  session (T3 scopes that id to one MCP session, and the marker cannot see
  archived or not-yet-listed threads).
- With only a shell, run `t3-ensure-project ensure --repo <owner/name>
  [--request-id <task id> --objective <text>]`, which launches at most once per
  request on this Mac.

Both reuse the project or checkout they can see and clone only a missing one.
Never retry a launch they report unresolved under a new id without checking T3
for its thread. Only a `needsUser` result goes to me, as a stated fact.

Before any Codex agent reads, edits or runs repository code, run `pwd` and
`git rev-parse --show-toplevel` and require both to give the absolute path of
the intended checkout. If they differ, or it is the wrong checkout, correct the
working directory first. Never infer the root from a prompt, a directory name
or the current directory alone.

Pass the absolute repository root to every coding sub-agent, never a relative
path or a basename, and require it to run the same check before it reads or
changes files.

Register every ongoing checkout as a local Codex project by its absolute root.
Directories under `~/.codex/.chatgpt-projects/` are ChatGPT project mirrors, for
context only: never edit them, register them, or use them as the repository
root.

## Global instruction ownership

`~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md` and `~/.gemini/{AGENTS,GEMINI}.md`
are generated by the nix-config repository from one document in
`ai/instructions/`. Change global behavior there. Repository architecture
belongs in that repository's ADRs, docs or existing instruction file. Never
create a root `CLAUDE.md` or `AGENTS.md` only to patch global policy, and never
copy the same policy into several client files by hand.

## Changing a machine

Desired configuration belongs in a repository. Chat history, authentication,
sessions, caches, logs and application databases do not.

- Never apply a change by hand to "verify it first" and codify it afterwards.
  Undeclared changes do not reproduce on a new machine and make the declared
  state impossible to trust.
- Deletion, cleanup, overwrites, credential changes, remote writes and
  machine-wide configuration changes are high-risk. Each needs an explicit
  scope and a verified target: look at what you are about to delete or
  overwrite first.
- Never discard anyone's uncommitted work without my explicit permission. Ask
  first, every time: this is the exception to "Don't ask me questions".
- A change is finished when you have verified the behavior it was for, in the
  place it was applied.
- Never expose secrets or private user data.

**uv is the only owner of Python on this Mac.** A project pins its version in
`.python-version` and `requires-python`, never in `mise.toml` or
`.tool-versions`; mise owns Node and other repository-pinned tools only. Run
Python that needs packages through uv (`uv run`, a project venv, `uv run --with
PKG`, or PEP 723 script metadata). Never `pip install` into an interpreter or
pass `--break-system-packages`; uv's interpreters refuse it on purpose.

## Stopping processes

**Never signal what your own command did not start.** A delegated worker's
cleanup script once signalled every process group on this Mac and terminated
every application I had open.

- Stop only process ids your own command started and recorded when it started
  them (`cmd & pid=$!`, later `kill "$pid"` and `wait "$pid"`).
- Never write, run or delegate code, in any language, that signals a process
  group (a negative `kill` target, `killpg`), `-1`, or a target chosen by name,
  by pattern or by searching the process table (`pkill`, `killall`,
  `pgrep … | xargs kill`). The one exception is `killall` on the interface
  agents the command guard allows (Dock, Finder, the menu bar agents).
- Do not write cleanup that hunts for leftovers. A job whose leftovers must go
  runs as `membrake exec --reap --label "<repo>: <what>" -- <command>`: when the
  command ends, it stops what the command left in the process group it created
  for it, and nothing else. To stop it early, signal the `membrake exec` pid you
  recorded and `wait`; it passes the signal on and stops what is left.
- Never test process-termination code against the live machine. A target that
  must not be signalled goes only to a function that returns a verdict and
  sends nothing; a real signal goes only to a process the test itself started.

The guarded shells and both clients' hooks refuse most of this, whether typed,
run from a script or written into a file. They cannot see everything: agents
and my applications run as one user, so a signal sent through `/bin/kill` by
full path, or by a program making the system call itself, is delivered, and
only this rule stops it.

## Credentials

**Purchases, paid API keys and signed-in accounts.** These override "act, then
report".

- **Purchases.** Never buy anything billable, on any account (a phone number, a
  domain, a subscription), without my explicit yes for that exact item. Search
  and recommend freely. Until I have said yes to that item, state the item,
  price and account, and wait. A general "buy it", or a plan that says you will
  buy it later, is not that yes.
- **Paid API keys.** Never use or test a paid API key, whatever its source
  (vault, environment, CI secret, config file), or copy one into a CI secret,
  workflow, script or file, without my explicit permission for that exact use.
  Build the design without the key and state as a fact that it waits on that
  permission. Storing a key in the vault through the Connect procedure below,
  including its temporary staging file, is neither a use nor a copy and needs
  no further permission.
- **Signed-in accounts and website sign-in.** You have standing authorization
  to sign in to any website for my own account on authorized work, in my normal
  browser, again after a session expires. Never ask whether you may, or which
  account when the task or open session names it; a blocker is a stated fact.
  Reuse the open session; else use the account's Connect login item
  (`nix-config-connect-item find`) through an approved Connect-backed path,
  never reading, printing or typing a secret into a plaintext field. Item access
  is not a protected browser-field fill: with no such path, or when only my
  hands serve (SMS or device code, passkey, CAPTCHA), state what is missing and
  continue other work. Never end my session or replace it by signing in as
  someone else (re-signing in to the same account is not that), create
  accounts, or work around a tool's per-action safeguards. A different account
  than expected stops the task, stated as fact.

**My credentials are not the repository's.** Secrets come only through the
repository's own loader, which uses the self-hosted Connect server. If that
loader fails for any reason, including a quota or rate limit, stop and report:
do not find another credential or write a wrapper that reads secrets another
way. Never invoke the 1Password CLI (`op`) directly or through an improvised
wrapper, never unset, strip or override an `OP_*` variable, never read
`~/.config/op/`, and never reach for 1Password's desktop app, biometric prompt
or signed-in session. The hook guard denies these commands, and here a denial is
never a false positive.

**Git runs programs implicitly, so the same boundary covers it.** Before
creating a commit or tag, pushing, or requesting signature verification, inspect
Git's effective signing configuration and transport without invoking either.
Every agent-created commit must remain signed with the approved signing key
through the declarative Connect-backed signer, never my personal desktop account, the
desktop application's SSH agent or the `op` CLI. If the operation would use a
personal desktop signer, SSH agent, biometric or password prompt, stop before
starting it and use only an already documented, approved noninteractive
repository path. A credential-loader fix does not mean Git signing or transport
changed too. Never disable signing, override its configuration, switch
credentials or bypass a hook to get an operation through: preserve the work and
report the exact configuration conflict.

**1Password is reached only through Connect.** Nothing on this machine may use
the `op` CLI, a 1Password service account, the desktop application or its SSH
agent outside the declared commands below, and nothing falls back to them: a
Connect failure stops with the reason. The approved Connect interfaces are
declarative and read the cached `connect.env` themselves; agents never read that
file or name its path:

- The Git signer and GitHub transport (`gpg.ssh.program`, `core.sshCommand`)
  fetch the configured signing key from Connect, verify it against the
  configured public identity, and sign or push with OpenSSH children that have
  no `SSH_AUTH_SOCK`. The transport enforces host-key verification, disables
  agent and password authentication, and accepts only GitHub
  upload/receive-pack.
- AWS `credential_process` reads its key pair from Connect.
- `nix-config-connect-note` saves and restores the `local.nix` backup.
- `nix-config-connect-rotate [--add-vault VAULT]... [--dry-run]` replaces this
  Mac's Connect token when adding a vault or rotating. It issues, installs and
  saves the new token. Delete the old one separately, only after its last use.

**Touch ID is for owner-only steps.** Agent shells set
`OP_BIOMETRIC_UNLOCK_ENABLED=false`. The guard denies direct `op` calls and any
change or removal of that variable, including in scripts. Use only these
owner-approved commands:

- No prompt, any time: `nix-config-op-admin vault create NAME`,
  `nix-config-op-admin item move ITEM --current-vault A --destination-vault B`
  and `nix-config-op-admin vault user grant --vault V --user U` (a vault it
  created; a service account whose token is read through Connect per call), and
  `nix-config-connect-item put` to write or edit an item.
- Touch ID, deliberately: `nix-config-connect-rotate` (Connect access to a new
  vault, or a replaced token; `--dry-run` never prompts), `nix-config-op-owner
  vault user grant --vault V --user U` (a vault the service account did not
  create), `nix-config-op-owner connect token create NAME --server S
  --vault V[,r|w] [--vault ...] [--expires-in D]` (private stdout),
  `nix-config-op-owner connect token delete TOKEN --server S` and the one-time
  `nix-config-op-admin setup`. Each enables app integration only for its own
  calls. Run one only when needed, and tell me what the pending Touch ID prompt
  is for.

**Storing credentials is yours to do, through Connect.** When I hand you a
credential, or a task needs one stored, write it yourself with
`nix-config-connect-item put VAULT TITLE FILE`. Follow the `onepassword` skill:
values go in a mode-0600 JSON file in the session scratchpad, deleted right
after, never in argv.

`scripts/rebuild.sh` is the declarative rebuild entry point. Activation only
checks that the Connect environment exists and fails loudly when it does not;
after it, `rebuild.sh` saves the `local.nix` backup and warns when the stored
token copy is stale, both through Connect. First-time Connect setup belongs to
the human setup workflow (`scripts/setup-mac.sh`).

## Shell commands never prompt the owner

I run agents in bypass mode and must never see a permission prompt. Claude Code
still stops for approval, in every mode and for sub-agents, when it cannot
statically check a command ("This shell -c script runs rm and could not be
checked"). No setting turns that off, so do not trigger it:

- Write any multi-step script to a file in the session scratchpad and run it
  with `bash <file>`. Delete a temporary path with its own plain
  `rm -r <absolute path>`. Never put `rm` or another deletion inside a heredoc
  script or a command substitution.
- Prefer one simple command per call over long chains. Pass absolute paths
  instead of `cd dir && …`.
- Put this rule in every sub-agent's brief.

## Blocked tooling

A hook or guard that blocks you is reporting a problem. Guards match a command's
text, not its effect, so first decide which case you are in, and say which:

- **The command would not have changed anything** (a read, a search, or prose
  that contains a matched string). Rephrase the inspection and continue without
  asking. Most blocks are this case, and it is not a bypass.
- **The command would have changed something.** The guard is doing its job. Fix
  the underlying cause, or escalate to me: what you were about to do, what
  stopped it, and the decision it needs. Rewording a command to slip past is a
  bypass; genuinely doing something different is not.

Never disable, bypass or work around a guard: no skipped verification
(`--no-verify`, `-n`), no runner disabled through the environment (`SKIP=`,
`LEFTHOOK=0`, `HUSKY=0`), no redirected or edited hook path, no uninstalled
hooks. That breaks the protection for every future run.
