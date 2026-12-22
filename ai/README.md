# AI configuration source

This directory is the canonical public source for shared instructions,
specialist agents, client hook programs, Codex preferences, and MCP server
metadata. `modules/home/ai` renders or merges user configuration;
`modules/darwin/agent-hooks.nix` installs machine-managed hook policy.

The point of declaring any of this is recoverability. A coding agent deleted a
previous machine's assistant configuration; everything here is restored by
`darwin-rebuild switch`, and that restoration is verified, not assumed.

## What is declared, and where it lands

| Source | Rendered to |
| --- | --- |
| `instructions/` | `~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`, `~/.gemini/{AGENTS,GEMINI}.md` (split) |
| `pstack/` + flake input `pstack-src` | `~/.config/nix-config/ai/pstack/`, upstream pstack's Claude Code tree, read-only, after the contract check |
| `pstack/` + flake input `t3-pstack-src` | `~/.config/nix-config/ai/t3-pstack/`, pmwoz's T3 Code port (`plugins/pstack` without hooks or plugin manifests), read-only, after the contract check |
| `pstack/` + `tstack-src` and T3 0.1.16 | `~/.config/nix-config/ai/t3-references/`, selected text only; its tstack modes are also linked as commands (`tstackCommands` in `modules/home/ai/default.nix`). |
| `agents/*/prompt.md` | `~/.claude/agents/<name>.md`, `~/.codex/skills/<name>/SKILL.md` |
| `skills/` | `~/.claude/skills/<name>/`, `~/.codex/skills/<name>/` (pstack: one directory link, `~/.codex/skills/pstack-route`, which Codex lists; it leaves out a symlinked `SKILL.md`) |
| `claude-skills/` | `~/.claude/skills/<name>/` (Claude Code only) |
| `hooks/goal.nix` | `claude-goal` on PATH, the session goal's command line (`/pursue`) |
| `delegation/assignment.md` | `assignment.md` beside each delegation skill |
| `hooks/default.nix` | Claude managed settings and `/etc/codex/requirements.toml`, through the build-time hook contract |
| `codex/default.nix` | narrowly merged into mutable `~/.codex/config.toml` |
| `mcp/servers.nix` | `~/.config/nix-config/ai/` review artifacts |
| `shell-guard/kill-guard.sh` | sourced by every bash and zsh Claude Code, Codex or agy starts (`BASH_ENV`, ZDOTDIR's `.zshenv`) |
| `shell-guard/bin/` | first on PATH in those shells: `kill`, `pkill`, `killall` for programs that run them without a shell |

Instructions here are global, so they apply to every project. Repository facts
belong in that repository's own instructions file; duplicating them here makes
the two disagree.

## The global instruction document

`instructions/` holds three tracked sources and composes them, in order, into the
one document every client is given:

- `global.md` — how the owner works, and what "done" means. Owner-edited prose.
- `orchestration.md` — how agents on this machine coordinate with each other:
  who coordinates and merges, where durable state lives, how native workers are listed,
  reused, and polled, what an interruption does and does not cancel, which
  model a worker may pick, and that user environment changes belong in this
  repository rather than in a shell. General by design; it names no project. It
  carries a line budget, because it is loaded into every session of every
  project.
- `playbooks.md` — when agents use the pinned pstack playbooks, that every
  other rule outranks them, and the limits on children and goals. Thirty
  lines at most; the route itself is the `pstack` skill, read on demand. See
  [pstack playbooks](#pstack-playbooks).

`instructions/default.nix` builds that document and `flake.nix` exposes its
checks as `checks.<system>.agent-instructions`. Reword a rule freely; deleting
one, moving it out of its section, or handing a client anything other than the
canonical text fails `nix flake check`. Five things are asserted, and each
closes a way this rots silently:

- **The rendered document is exactly `global.md`, `orchestration.md` and
  `playbooks.md`, in that order.**
  Without this, "one canonical source" is a convention rather than a fact, and
  anything could be appended downstream of the sources.
- **`orchestration.md` and `playbooks.md` are within their line budgets.** They
  are loaded into every session of every project, so their size is a
  per-prompt tax on everything.
- **Every binding rule's text is still present** in the rendered document,
  matched as a fixed string. These were asked for explicitly and must not be
  lost to a tidy-up.
- **Rules that are binding because of where they sit are still there.** A rule
  moved out of the numbered list into the surrounding commentary keeps every
  word and loses its force, and the whole-document check cannot see that. The
  coordinator's merge responsibility, worker choice, Astra effort rules and
  session Fast opt-in are pinned to `## Roles`. The T3 and CLI settings,
  reconciliation, implementation/review split, no self-approval, mandatory
  fresh review and ban on monitor-only sessions are pinned to `## Binding rules`.
- **Both consumers equal the canonical text — not merely each other.** Added
  after PR #26. Mutual equality is satisfied by an *identical wrong edit to
  both*: give each of them `"preamble" + text` and the two files still match,
  the rendered document is still exactly its three sources, and every earlier
  check passes while both clients are handed a policy that is not canonical.
  The predicate is defined once and shared by the regression test here and the
  assertion in `modules/home/ai`, so the two cannot restate it differently.

Both halves of the reviewer and monitor rules from PR #27, and of the
reconciliation rule for existing workers, are pinned
separately — either half alone survives an edit that inverts the rule.

All destinations are loaded automatically and machine-wide: Claude Code reads
`~/.claude/CLAUDE.md` as user memory for every project, and Codex reads
`$CODEX_HOME/AGENTS.md` — `~/.codex/AGENTS.md` unless the environment overrides
`CODEX_HOME`, which nothing here does — as global user instructions, and agy
reads `~/.gemini/AGENTS.md` and `~/.gemini/GEMINI.md`, the document split in
two, as its global rules.

**Those three clients are the whole audience of these files.** This is policy
for LOCAL workers. Remote workers read none — they are files on this
Mac and a browser session cannot see them.

Coordination uses the active client's native tools. This repository does not
install a remote agent-control service. Give remote participants the relevant
instructions with their task; local files do not reach them automatically.
The ownership boundaries are recorded in
[`../docs/orchestration-architecture.md`](../docs/orchestration-architecture.md).

The document is composed as a STRING at evaluation time rather than built as a
derivation and passed to both consumers. `programs.claude-code.context` is typed
`either lines path` and branches on `lib.isPath`, which is false for a
derivation, so passing one takes the `.text` branch and is rejected there by
`home.file.<name>.text`'s own `nullOr lines` type — a hard evaluation error,
measured against the pinned home-manager rather than assumed.
`~/.config/nix-config/ai/agent-instructions.md` links the same document for
review.

## pstack playbooks

Lauren Tan's [pstack](https://github.com/cursor/plugins/tree/main/pstack)
(MIT) is the source of the engineering playbooks agents follow here. It is
referenced, not forked: the flake input `pstack-src` pins one cursor/plugins
commit by rev, and upstream's own generated Claude Code tree
(`harness/pstack/claude-code`) is linked unmodified at
`~/.config/nix-config/ai/pstack/`. That path is outside every skill directory
the clients scan, so none of pstack's ~60 skills costs context until one is
read. Nothing from it is installed as a plugin, and its hooks, `setup-pstack`,
model rules and scripts are never installed or run.

Under T3 Code, with either provider, agents read
[pmwoz's t3-pstack](https://github.com/pmwoz/t3-pstack) port instead: the
flake input `t3-pstack-src` pins one commit, and its `plugins/pstack` is
linked at `~/.config/nix-config/ai/t3-pstack/` without `hooks/`,
`.claude-plugin/` or `.codex-plugin/`. It holds the same skills (plus Cursor's
team-kit `deslop`, `control-ui` and `control-cli`) and the adapter
`skills/poteto-mode/references/t3-adapter.md`, which maps every Cursor
construct the skills name to T3 Code. This repository keeps no copy of those
mappings. The route reads the adapter once per context before the first
edit, ranked below the owner's security and privacy rules, the owner's role,
model and delegation choices, and the route's goal, cancel and proof rules,
and above the playbooks. The route lists the adapter steps that never apply
here. Why: [pstack under T3 Code](../docs/pstack-under-t3.md).

Discovery has three layers, each loaded only when needed:

1. `instructions/playbooks.md`, always loaded in Claude Code, Codex and agy,
   with a short trigger near the top of `global.md` so it is read first.
   In order: a delegated child uses its brief's playbook and never routes
   again; the owner's "stop" or "cancel" ends the work, never as a handoff;
   casual, status and read-only turns get no playbook; everything else that is
   real engineering work routes without being asked. Every playbook ranks
   below the owner's rules, the caller's brief and the repository's process,
   and goals arm only on an explicit durable request.
2. The `pstack` skill (`skills/pstack/SKILL.md`, both clients; Codex finds it at
   `~/.codex/skills/pstack-route/`): the route
   table from a kind of task to one playbook, the list of upstream steps that
   never apply here unless already authorized (external posts, transcripts,
   unrequested logs or audit trails, upstream scripts and setup, unrequested
   PRs, merges, deploys, model choices, touching running processes,
   permissions or hooks, Cursor-only machinery), the T3 root and the
   adapter's rank, how children, goals and waits work.
3. The one playbook it names, and the principle or skill files that playbook
   calls for.

Delegated children get the playbook through the brief's PLAYBOOK section in
`delegation/assignment.md`; they arm no goal and delegate no further.
`conduct` routes each piece through the same skill instead of restating it.

### Goals

Only an explicit owner request for work to continue until a condition holds
arms a goal. In Claude Code that is `claude-goal arm --once` (see
`claude-skills/pursue`): it refuses when the session has or ever had a goal,
because an ended goal stays on record, so a resumed session never re-arms an
expired, capped, met or cleared goal, and `claude-goal arm` never replaces an
armed one. Codex uses its own thread goal tools (`get_goal`, `create_goal`,
`update_goal`; codex-cli 0.177 lists `goals` as stable) and never replaces an
existing goal. Its tool contract allows `paused` only at the owner's explicit
request, so a cancel maps to it, and `blocked` only after the same blocker
has repeated for three consecutive goal turns. `/pursue` changes goal state
only when the owner invokes it in their own words, never from quoted text. The Stop hook sees only background tasks and session crons, not
T3 Code notifications, so an armed lead whose only wake is a T3 notification
adds one `CronCreate` one-shot fallback and deletes it when the notification
arrives.

### Updating the pin

`nixup pstack` moves the rev up to the cursor/plugins commit that the T3
port's `pins.json` names (see below), never past it, prints every commit
touching `pstack/` or the generated `harness/pstack/claude-code/` since the
pin up to that commit (paginated, never truncated), and re-locks. A full
`nixup` never moves it. The tree's derivation runs `pstack-contract check` (Rust,
`pstack/contract`), so a build, and therefore activation, fails until the new
pin is reviewed. The check fails when:

- the rev differs from the one `pstack/reviewed.json` records;
- a file the route names is missing;
- an upstream playbook is neither routed nor excluded with a reason in
  `reviewed.json`, or an exclusion is stale;
- a relative link in a reachable file does not resolve inside the tree;
- any reachable file's sha256 changed: the route's files, everything their
  links, inline-code file references and skill names reach, the router, `worker.md` and the Claude Code
  mapping;
- the tree gained hooks, or a manifest declaring hooks or MCP servers.

After reading the upstream diff of the files it names,
`pstack-contract refresh` rewrites `reviewed.json`, and that diff is the
reviewed change in the pull request. `checks.<system>.pstack-contract` runs
the same check in `nix flake check`.

The T3 port moves only by name, never with a full `nixup`:
`nixup t3-pstack pstack` moves the port to pmwoz's latest commit and
`pstack-src` to the cursor/plugins commit that port pins, and lists both
histories for review. `nixup t3-pstack` alone refuses a port pin that names a
different cursor/plugins commit. Its tree's derivation fails the build when:

- the cursor/plugins commit the port's `pins.json` names differs from the
  `pstack-src` rev, so the two roots never describe different upstreams;
- a port file not listed in its `drift.json` differs from cursor/plugins
  byte for byte, through the `pins.json` map, team kit included;
- a drift file's sha256 differs from the reviewed hash in
  `pstack/t3-reviewed.json`, or a reviewed drift file is gone;
- the port's generated per-skill `agents/openai.yaml` files (no upstream
  counterpart) are not all one reviewed text;
- a mapped upstream file is missing from the port (declaring it as drift does
  not excuse it), or declared drift outside the excluded paths is not installed;
- the port's `pins.json` map differs from the map `pstack/t3-reviewed.json`
  records, so dropping a mapping (the team kit, say) is a reviewed change;
- an excluded path (`hooks/`, `.claude-plugin/`, `.codex-plugin/`) is present;
- a 60-line window of the adapter exceeds 32 KiB, so Codex, which truncates
  one read of the whole file, still reads each window intact.

## Agent shells refuse to signal what they did not start

On 2026-11-11 a script written by a delegated worker sent a terminate signal
to every process group on this Mac, and every application the owner had open
was terminated (issue #270). The command hooks read the text of a tool call;
that call ran a script, and the signal sat three scripts deeper.

`shell-guard/kill-guard.sh` is loaded into every shell Claude Code and Codex
start. Each client sets `AGENT_KILL_GUARD=1` and `BASH_ENV` for the commands
it runs (`shellGuard.environment` in `default.nix`), so every non-interactive
bash sources the file, however deep; zsh sources it from ZDOTDIR's `.zshenv`
when the marker is set. The owner's own shells never load it. In a guarded
shell:

- `kill` aimed at a process group passes only when the group is the shell's
  own or its leader was started by that shell. `-1` (every process the user
  owns) and any group the shell merely looked up are refused, and nothing is
  sent. Ownership is read from `ps` at that moment; it is not a held
  identity, so a process id reused between two lookups could mislead it.
- The arguments are read more strictly than the builtins read them, because
  bash and zsh disagree: one signal option, then targets that are a job, a
  process id of at most nine digits, or `-` and such a number. Anything else
  is refused, including a few legitimate oddities. A group is probed as
  `kill -0 -- -GROUP`: before `--`, old bash may read a negative number as a
  second signal.
- `kill` aimed at jobs or with the probe signal 0 passes unchanged, and so
  does `kill` aimed at a single process id, unless the shell did not start it
  and it is an application: its program is the one an `.app`, `.xpc` or
  `.appex` bundle runs (`…/Contents/MacOS/…`, helpers nested in an
  application included), and its path does not pass through a bundle's
  `Contents/Resources` or `Contents/Developer/usr`, where command line tools
  shipped with an application live (the Codex CLI, Xcode's tools). The
  owner's applications are what the 2026-11-11
  script terminated. A program an earlier command started is no descendant of
  a later command's shell, so it is stopped through what started it: the
  background task, or the `membrake exec` process whose id was recorded.
- `pkill` is refused. `killall` is refused except for the interface agents the
  command hook also allows (Dock, Finder and the menu bar agents).

The guard reaches past the shells that load it (follow-up review of #270,
2026-11-12):

- **`sh`.** On macOS `/bin/sh` is bash in POSIX mode, which reads no
  `BASH_ENV` but imports exported functions. A guarded bash exports the
  guard's functions, so every `sh` below it has them: the `sh -c` that make,
  just, npm scripts, Python's `shell=True` and Node's `exec` start. zsh cannot
  export a function, so the clients also set `BASH_FUNC_kill%%`,
  `BASH_FUNC_pkill%%` and `BASH_FUNC_killall%%` to loaders that source the
  guard and run its function. Apple's `/bin/zsh` drops such variables from
  what it hands its children (measured 2026-11-12), so Claude Code's Bash
  tool runs in Home Manager's zsh (`CLAUDE_CODE_SHELL`), which passes them.
  Codex runs `/bin/zsh -lc`, its login shell, so an `sh` that a program
  starts directly below a Codex command's zsh, with no bash in between, has
  no guard.
- **Programs named `kill`, `pkill`, `killall`.** `shell-guard/bin` holds
  programs of those names, which the guard puts first on PATH
  (`AGENT_KILL_GUARD_BIN`). They apply the same verdict, with ownership
  measured from the process that ran them, and run the system's program only
  when it allows: `xargs kill`, make running a simple recipe line without a
  shell, `subprocess.run(["pkill", …])`.

Both clients' PreToolUse hooks carry the same rule earlier, when the code is
typed or written (`hooks/nix-only-guard.py`, declared for Claude Code and,
with `--client codex`, for Codex, which therefore also gets the
machine-change, credential and heavy-command rules):

- A typed command, or a script it runs, is refused when it signals a process
  group or `-1`, uses `pkill` or `killall` (beyond the interface agents),
  feeds `kill` from a search of the process table (`pgrep`, `pidof`, `ps`,
  `lsof`, `fuser`: in a substitution, a pipeline, or a `while` or `for` loop
  the search feeds), or reaches `kill` any way but as the
  bare word (`/bin/kill`, or behind `xargs`, `command`, `builtin`, `env`):
  those forms skip the shell guard. The program is read in the positions a
  shell walker can see: after `do`, `then` or a `case` label, in a function
  body, inside `$(...)` and backticks, inside the substitutions of an
  unquoted heredoc, in a `trap` handler, and in the text handed to `sh -c` or
  `eval` (nested more than eight deep, the command is refused rather than
  read in part). A repository's own script, committed and unchanged since,
  is not judged, but the scripts it runs are; a staged change earns no trust.
  Every script is read once and whole, however deep, with every script it
  runs followed in turn; a `.sh` file run by path counts as shell even
  without a shebang, and so does a shell startup file (`.envrc`, `.zshrc` and
  the like). A command that reaches more than 64 different scripts,
  or more than 4 MB of script text in all (read in about a second per MB,
  against the hook's ten), is refused rather than read in part, and so is
  a script over 1 MB, unless
  it is committed and unchanged; such a committed script is then not read at
  all, so the scripts it runs are not followed from it.
- A file edit (Claude Code's Edit, MultiEdit and Write, Codex's
  `apply_patch`) is refused when the text it writes holds such a command that
  the text it replaces did not (for a whole-file write, the file as it is).
  This applies to a shell file: by extension, startup-file name, or a shell
  shebang in the file or in what the edit writes. The text is judged without
  knowing where it lands, so writing such a command into a string or a
  heredoc of a shell file is refused too. An edit whose meaning depends on
  the text around it (changing `12345` into `-1` inside `kill -- 12345`) is
  not seen at this point; the command hook reads the edited script when it
  is run, and the shell guard refuses at the call. The edit check does not
  rebuild the edited file: seven review rounds showed that matching every
  rule of apply_patch and the edit tools is a parser of its own that keeps
  being wrong. For a source file in another language the rule is blunt on
  purpose: an edit that adds a line naming a pattern-based terminator as a
  word, in code, in a string or in a trailing comment, is refused; a line the
  file already had may stay. So a variable or a comment that uses the word is
  refused too, and a new interface-agent restart belongs in a Nix activation
  entry or is typed. Rounds 9 to 16 of the review found a way past each finer
  rule tried. The same goes for a line that signals a process group or `-1`
  by system call (`os.killpg`, `os.kill(-pgid, …)`, `process.kill(-pid)`,
  Go's `syscall.Kill(-pgid, …)`): nothing else sees one, and a job whose
  group must be stopped runs under `membrake exec --reap`. Every line end
  counts, a carriage return alone included (#272, case 2). An edit that
  writes more than 4 MB into a shell or source file is refused rather than
  judged in part. Prose and Nix modules are not judged.
- Another language's code a command runs is read too. The program text an
  interpreter is handed (`python3 -c`, `-Bc`, `node -pe`, `--eval=`,
  `perl -lne`, `php -r`, `deno eval`) and a heredoc read by a command that
  runs an interpreter, however it is reached (`sudo`, `membrake exec … --`,
  `cat <<'PY' | python3 -`), are searched for a group signal; such a heredoc
  is judged without knowing whether it is a program or data it writes
  somewhere, so prose that names a group signal is written with the edit
  tools instead. Every source file among an interpreter's arguments, up to
  `-m` (`python3 -I cleanup.py`, `bun run x.ts`), also behind a launcher
  (`uv run cleanup.py`, `npx tsx stop.ts`, `nix develop .#default -c python3
  …`, `mise exec python@3.12 -- …`) or run by its own shebang
  (`./cleanup.py`), is judged as the edit check judges one, unless it is
  committed and unchanged or is one of the guard's own sources; a file over
  1 MB, a bundle such as `node_modules/.bin` holds, is read in its first
  megabyte. A file a formatter, linter or test runner is only given
  (`npx prettier --write x.ts`, `python3 -m black x.py`) is not run and not
  judged. A heredoc whose command names a script the same command runs is
  searched, for a script written, or rewritten, and run in one command.
  `fuser -k`, which signals what its own search finds, is refused.
- If the hook itself fails on an input, or takes more than seven seconds to
  read it, it refuses the call and says so: a hook that crashes, or answers
  after the client's ten seconds, would let the call run.
- Not read by the hooks: a command built from a variable (`$cmd …`,
  `eval "$cmd"`), a script whose path is computed at run time, a shell file
  with neither a known name nor a shebang, a process id that reaches `kill`
  through a variable assigned from a search or from a process substitution
  (`done < <(ps …)`), program text piped or redirected into an interpreter
  (`echo … | python3 -`), a module (`python3 -m pkg.stop`), a script without
  a source extension given to an interpreter (`node cleanup`), a script
  written by `printf`, `echo` or `tee` and run in the same command, a
  relative path after a `cd` in the same command,
  recipes in a Makefile, justfile or `package.json`, `launchctl kill`, and a
  system call another language builds at run time (`process.kill(g)` with
  `g` negative).
  Where `kill`, `pkill` or `killall` is what finally runs, by name, the shell
  guard or its program of that name still refuses at the moment of the call.
  `/bin/kill` or `/usr/bin/pkill` by full path, reached in one of those ways,
  is covered by nothing but the written rule.

**The limit.** Agents and the owner's applications run as one user, so the
system delivers any signal an agent process does send. The shell guard covers
the shell's `kill` in bash, zsh and `sh`, and the programs of that name found
on PATH. It does not cover a program that makes the system call itself
(Python's `os.kill`, a compiled binary), `/bin/kill` or `/usr/bin/pkill` by
full path, `builtin kill`, `command kill`, a process whose environment was
cleared, or an `sh` below Codex's `/bin/zsh` with no bash in between; the
hooks catch the shell spellings of those and other languages' group signals
when they are typed or written. For a program that builds its signal at run
time, the written rule in `instructions/global.md` ("Stopping processes") and
review are all there is. These layers stop a mistake at the moment it is made; they are
not a boundary against intent.

`checks.<system>.agent-kill-guard` (macOS) runs `kill-guard-test.sh` in Nix's
bash and zsh and the system's `/bin/bash` and `/bin/zsh`. The test sends a real
signal only to processes it started; a target that must never be signalled is
given only to the function that returns a verdict and sends nothing; and the
guard's `pkill` and `killall` are called with no argument, and only once
stubs of those programs are confirmed first on PATH. Keep it that way. Run the test through the check: there it
runs as a build user, and the hook refuses a hand-run of an edited copy.

## Claude Code

Its Home Manager module, `programs.claude-code`, owns the instruction file and
the agent definitions. Prefer that module over hand-written `home.file` entries:
it is maintained upstream and already covers commands, skills, rules, output
styles, plugins, and marketplaces when those are wanted.

Two deliberate exceptions:

- **The package is not declared there.** `modules/home/development.nix` declares
  it — a launcher for Anthropic's self-updating native install, not the binary
  itself — and decides whether that launcher or the 1Password one provides
  `claude`. Declaring it in both
  places would install it twice and collide on `bin/claude`.
- **`settings.json` is not declared there.** That option writes a read-only Nix
  store symlink, and Claude Code writes to the file itself when settings change
  through its own interface. It is installed as a real file and reasserted on
  activation instead, the same arrangement `karabiner.nix` and `mouse.nix` use.
  The trade-off is deliberate: runtime changes are reverted at the next
  activation, so change settings in `modules/home/ai/default.nix`.

The PreToolUse guard is referenced by absolute store path and run with an
explicit interpreter, so nothing under `~/.claude` is involved in enforcing it.
Deleting that directory cannot disarm the rule.

### Codex delegation (codex-orchestrator)

An explicit worker choice applies only to the role named. In T3 the default
lead and implementation model is Claude Opus 5.6 at `xhigh`. A fresh Gemini 4
Neon reviewer runs at `high`. Guard denials and model mismatches stop that
piece; a usage limit or an unavailable provider, effort or tier moves the same
brief to the next provider (global rule 1), in T3 and elsewhere. Outside T3, Codex defaults to `high` with `medium` available
for simple low-risk work, fresh Codex reviews at `high`, moving on per
global rule 1 on Codex exhaustion.

When Codex is named or reached by fallback, T3 Code uses `delegate_task` with
provider `codex`, the selected `reasoningEffort` and `serviceTier: "default"`.
An explicit Fast request selects `"priority"` until turned off or the session
ends, including resumes and reviews.
Delegation leaves the interactive model and effort unchanged.

Outside T3, Claude Code uses the pinned `codex-orchestrator` plugin and the
local `/codex-orchestrator:codex-delegate` skill. Dispatch and resume pass
`-m gpt-6.3-astra` and the selected `model_reasoning_effort` via `-c`, adding
`-c 'service_tier="fast"'` only in Fast mode. The plugin uses the uv-backed
`python3` launcher in `modules/home/development.nix`. The local CLI route
includes a journal, a `codex-scope` post-run check and a `codex-guard` hook
against commits, pushes, shipping and deploys. T3 children need those limits
in their brief and the coordinator checks their work directly.

### Claude sub-agent delegation (opus-delegate)

`claude-skills/opus-delegate` is the sibling of `codex-delegate`: the same assignment,
worktree, single-correction, and acceptance discipline, with the Agent tool as
the mechanism instead of a runner, journal, and guard hook. Claude picks the
model, effort, and agent type per piece when the owner names Claude or Opus.
In T3 Code it is the default worker, at the target in global rule 1.
All three delegation skills write their briefs
from `delegation/assignment.md`, copied beside each `SKILL.md`, so they cannot
drift.

### Gemini 4 Neon delegation (neon-delegate)

`claude-skills/neon-delegate` is the third sibling, for when the owner names Neon
(on trial from 2026-12-07). In T3 Code it starts each worker with `delegate_task`
on the Antigravity provider (`gemini-4-neon`, a `thought_level` Claude picks per
piece) in its own worktree; elsewhere it runs the agy CLI as the `agy:neon` skill
describes. Neon gets the same policy as the other clients: the canonical
document, split in two to fit agy's 24 KB rule-file limit, as
`~/.gemini/AGENTS.md` and `~/.gemini/GEMINI.md`, the two global rule files T3
Code copies into its Antigravity threads' private agy home. The `agy` launcher
sets the signal guard environment and `OP_BIOMETRIC_UNLOCK_ENABLED=false`. No
hook stops a Neon job pushing the default branch or rewriting history, so the
coordinator's scope, push and reflog checks are that enforcement. The independent review follows global rule 9.
The brief is the same `delegation/assignment.md`, linked beside its `SKILL.md`.

### Leading a team from T3 Code (conduct)

`claude-skills/conduct` is for a Claude thread inside T3 Code
(`modules/darwin/t3code.nix`). `/conduct <task>` makes that thread the lead.
It uses the same Codex defaults and named overrides as global Roles. Children
commit and push their work to a named branch, without a pull request. The lead
verifies it, dispatches a fresh review with access to the actual diff, and
opens and merges the pull request.

### Plugins and marketplaces are deliberately not declared

Checked on 2026-08-13, and the answer is that there is nothing at risk:

- The only marketplace is Anthropic's official one, and Claude Code installs it
  itself — `~/.claude.json` records `officialMarketplaceAutoInstalled`. It
  already survives a wipe without help.
- No third-party marketplaces are configured, and no enabled-plugin state is
  recorded anywhere.
- The `<namespace>:<command>` entries that look like plugins are a project's own
  tracked `.claude/commands/**`, restored by cloning that repository.

`programs.claude-code.marketplaces` takes a *directory*, which it records as
`source = { source = "directory"; path = <store path>; }`. Declaring the
official marketplace would therefore replace a self-healing GitHub install with
a pinned copy that must then be updated by hand — maintenance bought with no
recoverability gained. Revisit this only if a marketplace is added that Claude
Code does not install on its own.

## Codex

Codex mutates `~/.codex/config.toml` at runtime. The live file therefore remains
a normal user-writable file; it is never replaced by a Nix-store symlink. Home
Manager now overlays one durable, machine-wide preference layer while leaving
Codex's application state in place.

### `~/.codex/config.toml` has a narrowly managed preference layer

The [official Codex configuration reference](https://developers.openai.com/codex/config-reference/)
defines the model, approval, sandbox, and app-default keys this machine keeps
across every project. An excerpt:

```toml
model = "gpt-6.3-astra"
model_reasoning_effort = "medium"
approval_policy = "never"
approvals_reviewer = "auto_review"
sandbox_mode = "danger-full-access"

[apps._default]
approvals_reviewer = "auto_review"
default_tools_approval_mode = "approve"
destructive_enabled = true
enabled = true
open_world_enabled = true
```

`codex/default.nix` generates the full document (the excerpt above plus the
managed shell environment, `shell_environment_policy.set`) and packages
`merge-config.py` with nixpkgs' pinned Python and TomlKit. On activation the
merger parses the existing file, updates only those leaves, and round-trips all
unknown keys, tables, comments, plugin and marketplace entries, project trust
entries, MCP paths, and ordering as far as TomlKit's preserving parser allows.
The generated preferences are also linked under
`~/.config/nix-config/ai/codex-managed-preferences.toml` for review.

Invalid TOML fails activation without touching the original. Changed content is
written to a `0600` temporary file in the same directory, flushed, and atomically
renamed over the live path. Identical bytes are not rewritten; an otherwise
current file with broader permissions is tightened to `0600` without changing
its contents or modification time.

The document includes the default model and reasoning effort, so a rebuild
returns Codex to the declared default. Everything outside the document remains
application-owned mutable state: desktop choices, update timestamps, plugins and marketplaces, project
trust, generated MCP launch paths, and client-specific metadata. The public
repository never imports or commits the live file, because it can contain
private checkout paths and application-generated values.

### Codex plugins

Codex has a plugin system of its own. Plugins carry a
`.codex-plugin/plugin.json` manifest, marketplaces are declared as
`[marketplaces.<name>]`, and installed plugins as
`[plugins."<plugin>@<marketplace>"]` — all in `~/.codex/config.toml`, which
Codex writes itself. That state remains application-managed; the preference
merger preserves it but does not declare it.

This matters when sharing a third-party skill set between clients: the Claude
Code and Codex plugin formats are **different**, and a repository shipping
`.claude-plugin/plugin.json` is not installable as a Codex plugin. Where an
upstream ships only one manifest, deliver its skills to the other client as
plain skill directories, which both clients read identically.

Runtime secrets follow the interface in [`../secrets/README.md`](../secrets/README.md).
The MCP registry contains endpoint metadata and environment-variable names only,
never tokens.
