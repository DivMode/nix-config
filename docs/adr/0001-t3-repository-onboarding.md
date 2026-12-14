# ADR 0001: Repository onboarding for T3 Code launches

- Status: accepted
- Date: 2026-12-14
- Checked against: T3 Code 0.1.16 (app, CLI launcher and background service)

## Context

A repository can exist on GitHub, and even be checked out in the developer
folder, without being a project in this Mac's T3 environment. A launch aimed
at it then stops until someone adds the folder in T3's UI. The owner wants
routine, authorized launches to need no manual registration, from two kinds
of caller:

1. **External orchestrators** (ChatGPT, Dot) that reach T3 through T3's own
   MCP connector. T3 serves it at `/mcp` with OAuth (`oauth/mcp/*`), relayed
   by T3 Connect. Its tool catalog is T3's: `t3_project_list`,
   `t3_project_read`, `t3_project_clone`, `t3_project_create`,
   `t3_project_update`, `t3_thread_launch`, and the rest.
2. **Local agents and scripts** on this Mac: T3 threads (Claude, Codex,
   Antigravity), Claude Code and Codex sessions, scheduled jobs.

## What already exists

Checked in the 0.1.16 server and CLI bundles
(`app.asar/apps/server/dist/{server,binCli}-*.mjs`):

- **No native "ensure project".** `--auto-bootstrap-project-from-cwd` only
  registers the folder a server starts in. `t3_project_create` rejects an
  already registered folder. Remote delegation
  (`RemoteDelegation.resolveRemoteProject`) already pages `t3_project_list`
  and matches `repositoryIdentity.canonicalKey`. When nothing matches, it
  fails and suggests `t3_project_clone` then `t3_project_create`. It does not
  onboard.
- **The MCP launch is already idempotent.** `t3_thread_launch` with a
  `clientRequestId` gives a deterministic thread id (`mcp:launch:<hash>`), so
  repeating the call returns the same thread.
- **The CLI covers part of it.**
  - `t3 project add <path>` matches the exact workspace root. It creates the
    project, unarchives an archived one, or fails with
    `ProjectAlreadyExistsError`.
  - `t3 thread list --project <path> --json` is a read-only lookup.
  - `t3 thread start` launches, but it has **no idempotency key**.
  - There is **no CLI project listing**, so a local caller cannot see
    `repositoryIdentity`.
- **T3 workflows** (`t3 workflow start --key`) are idempotent, durable runs.
  But they are a Labs feature that is off on this server, and the MCP catalog
  exposes only `t3_workflow_stop`.
- **Repository identity is resolved asynchronously.** A fresh
  `t3_project_create` can return `repositoryIdentity: null`, and a later
  `t3_project_read` fills it in. This was seen in the incident that prompted
  this record.
- **The rest of this repository has no owner for this.** Command Governor
  (`modules/home/command-governor.nix`) is a separate agent harness, BareDeck
  is the deck, and `t3-service-handoff` moves the server. None of them
  registers projects.

## Decision

Two surfaces, one procedure. Neither adds a service, a database write, or a
second source of configuration.

1. **Callers that have T3's MCP tools follow the MCP recipe** in
   `docs/operations/t3-repository-onboarding.md`, using only T3's existing
   tools. That covers external orchestrators and T3's own threads, whose
   `t3_thread_launch` `clientRequestId` is T3's native launch idempotency.
   This repository **cannot add a tool to that connector**: the
   catalog is T3's code, and MCP servers configured for T3's agents
   (`t3_mcp_server_update`) are not exposed through `/mcp`. A locally
   installed command is therefore not something ChatGPT can call, and the
   documentation says so.
2. **Callers with only a shell run `t3-ensure-project`**: Claude Code or
   Codex outside T3, scripts and scheduled jobs. It is a small Rust command
   declared in `modules/home/t3-ensure-project.nix`. It runs the same
   procedure in one step, with checks the MCP tools cannot make:
   - It finds the checkout by its origin among the developer folder's direct
     children, skipping hidden folders and linked worktrees, so it never
     clones a second copy under another name.
   - It refuses a symlink, a non-empty non-git folder, a linked worktree or a
     wrong origin, and changes nothing when it does.
   - It proves access with `git ls-remote` before writing anything. It clones
     beside the destination and renames into place, so no half-written
     checkout is ever left at the destination.
   - It registers with `t3 project add`, then confirms through a bounded,
     read-only `t3 thread list` lookup. It never calls `add` a second time to
     confirm.
   - It re-reads the origin right before registering.
   - It launches with `t3 thread start --worktree origin/<default>` after
     fetching that branch.
   - It holds a lock per repository, and keeps a ledger with one record per
     request id. That ledger provides the idempotency `t3 thread start`
     lacks. A launch requires the caller's request id; a derived one would
     never expire, so a routine objective could never run twice.
     - A repeated request returns the recorded thread without any git or T3
       call.
     - A lost reply is adopted, not launched again: the one thread with the
       same title, created after the claim, that no other request recorded.
     - The same id used for a different repository or objective is refused.
   - It prints one JSON object with a status, details and a remediation. The
     statuses that need a person are access, a conflicting folder, another
     environment, and a reused request id. Everything else is routine or
     retryable.

The developer folder is derived from the nix-config checkout in `local.nix`,
the same way `modules/darwin/t3code.nix` derives `addProjectBaseDirectory`.

## Rejected

- **A wrapper MCP server for ChatGPT.** It cannot be added to T3's `/mcp`
  catalog. A second public MCP endpoint would mean a new OAuth surface and a
  tunnel. This repository retired its last one (Tandem, 2026-09-06).
- **A T3 workflow.** It is a Labs feature that is off, it cannot be started
  from the connector, and turning Labs on is a live preference change beyond
  this task.
- **Reading or writing `statev2.sqlite`.** Its schema is internal and
  unsupported. Every write goes through T3's command path.
- **One umbrella project over the developer folder.** T3 discovers
  repositories inside a project's root, but threads would then run at the
  umbrella root. Per-repository identity, worktree base and project defaults
  would be lost.

## Consequences and limits

- `t3-ensure-project` sees projects only by path. A project registered for
  the same repository at a path outside the developer folder is invisible to
  it, and it would onboard the conventional checkout beside it. The
  machine's rule is that checkouts live in the developer folder, and the MCP
  recipe (which lists by canonical key) has no such gap.
- It acts on the environment it runs in. `--environment-id` guards against
  a mismatch. A linked machine runs its own copy, or the caller uses the MCP
  recipe with that `environmentId`.
- GitHub repositories only, matching T3's `github.com/<owner>/<name>` key.
- Access problems stay a person's job. Expired or missing credentials, no
  access to a private repository, and an unreachable network are reported,
  never worked around. The tool never changes credentials or remotes, never
  resets, overwrites or deletes a checkout, and never creates a GitHub
  repository.
- If T3 adds an idempotency key to `t3 thread start`, a project listing to
  the CLI, or an "ensure project" tool to the connector, the matching part of
  this command should be replaced by it.
