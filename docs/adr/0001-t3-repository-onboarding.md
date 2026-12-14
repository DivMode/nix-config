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
- **The MCP launch is idempotent within one MCP session.**
  `t3_thread_launch` with a `clientRequestId` gives a deterministic thread id
  (`mcp:launch:<hash>`), so repeating the call from the same session returns
  the same thread.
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
   tools. That covers external orchestrators and T3's own threads. Their
   launch is idempotent through T3's `clientRequestId` within one MCP
   session only. Across sessions a title marker checked with
   `t3_thread_list` `titleContains` catches a retry once the earlier thread
   is listed, but not a concurrent attempt, a thread T3 has not listed yet,
   or an archived one; the recipe says so and asks for one owner per
   request.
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
     lacks: the CLI calls `t3_thread_launch` without a `clientRequestId`
     and has no flag for one. A launch requires the caller's request id; a
     derived one would never expire, so a routine objective could never run
     twice.
     - The record moves `claimed` → `submitting` → `launched`, written
       durably before each step, and the thread title ends in a marker
       derived from the request id.
     - Only a failure T3's code reports before creating a thread reopens a
       request. Any other failure (timeout, lost reply, unreachable server)
       is ambiguous: the tool looks for the marker a bounded number of
       times, adopts exactly one match, and otherwise reports
       `launch_unresolved`. It never submits that request again, because a
       thread nobody can see yet is not proof that none was made.
     - A repeated request returns the recorded thread without any git or T3
       call. The same id with any other parameter is refused.
   - (Superseded 2026-12-14: the first version adopted any same-titled
     thread created after the claim, and relaunched when none was visible.
     That could adopt an unrelated thread and duplicate a launch whose reply
     was lost.)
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
  machine's rule is that checkouts live in the developer folder. The MCP
  recipe has the opposite gap: it lists projects by canonical key but cannot
  list folders, so an unregistered checkout under another folder name is
  invisible to it, and it clones a second copy at the conventional path.
- The MCP recipe never deletes a project it registered for the wrong folder:
  between its create and a delete, another caller may have adopted it. It
  reports `checkout_conflict` with the project id instead.
- It acts on the environment it runs in. `--environment-id` guards against
  a mismatch. A linked machine runs its own copy, or the caller uses the MCP
  recipe with that `environmentId`.
- GitHub repositories only, matching T3's `github.com/<owner>/<name>` key.
- Access problems stay a person's job. Expired or missing credentials, no
  access to a private repository, and an unreachable network are reported,
  never worked around. The tool never changes credentials or remotes, never
  resets, overwrites or deletes a checkout, and never creates a GitHub
  repository.

## Upstream requests

Each would let a part of this be deleted. None is filed from here; they are
recorded so the next T3 release can be checked against them.

1. `t3 thread start --client-request-id <id>`, passed to `t3_thread_launch`.
   The ledger's states and the title marker would then be unnecessary: T3
   already derives the thread id from that key.
2. `t3 project list --json` with `repositoryIdentity`, so a shell caller can
   find a project by canonical key, as the MCP recipe does.
3. A launch key scoped to the caller rather than the MCP session.
   `t3_thread_launch` hashes `clientRequestId` with `client:<sessionId>`
   (connector) or the agent's provider session, so a retry from a new
   session launches again. The recipe's title check covers that only once
   the earlier thread is listed and not archived.
4. An "ensure project" MCP tool (find by key, else clone into the configured
   `addProjectBaseDirectory` and register), or at least that directory and a
   repository's default branch in `t3_environment_read` /
   `t3_project_read`, and a specific error from `t3_project_create` for a
   missing folder.
