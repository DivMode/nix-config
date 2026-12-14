# Repository onboarding for T3 launches

How a caller gets a GitHub repository into this Mac's T3 Code environment and
starts work there, with nobody adding a folder in T3's UI. The decision and
its limits are in [ADR 0001](../adr/0001-t3-repository-onboarding.md).
Checked against T3 Code 0.1.16 on 2026-12-14.

| Caller | What it can call | Use |
| --- | --- | --- |
| ChatGPT, Dot, any orchestrator on T3's MCP connector | T3's own MCP tools | [The MCP recipe](#the-mcp-recipe) |
| A T3 thread | T3's MCP tools and a shell | The MCP recipe |
| Claude Code or Codex outside T3, a script or job on this Mac | A shell only | [`t3-ensure-project`](#t3-ensure-project) |

**This document is not enforced on external callers.** ChatGPT and Dot follow
the recipe only if their own instructions carry it; nothing in this
repository can make them, and they cannot call `t3-ensure-project`: the
connector's tool catalog is T3's code, and MCP servers configured for T3's
agents are not exposed through it. Local agents get the rule from
`ai/instructions/global.md`.

## The MCP recipe

Every call is an existing T3 tool. Pass the same `environmentId` to each
call when the target is a linked machine.

1. **Key.** Reduce the input to `owner/name` (from `owner/name`,
   `https://github.com/owner/name(.git)`, `git@github.com:owner/name(.git)`
   or `ssh://git@github.com/owner/name`, dropping any credentials). The key
   is `github.com/<owner>/<name>` in lower case.
2. **Find.** Page `t3_project_list` (`limit: 100`, follow `nextCursor`) and
   keep projects whose `repositoryIdentity.canonicalKey` is the key. When
   none match, list once more from the start (pages can shift).
   - One: use it; go to step 6.
   - Several: use the one whose `workspaceRoot` ends in `/<name>`; otherwise
     stop with `ambiguous_checkout`.
3. **Folder.** The developer folder is the parent of the `workspaceRoot`
   whose key ends in `/nix-config`. None or several: stop with
   `no_developer_folder`. The destination is `<developer folder>/<name>`.
4. **Clone.** `t3_project_clone` with
   `remoteUrl: "git@github.com:<owner>/<name>.git"` and `destinationPath`.
   This is also the test of the destination, and it never overwrites:
   - Success: the folder was missing or empty and now holds the clone.
   - "Destination path already exists and is not empty.": something is
     there; step 5 decides what.
   - An authentication or not-found error needs a person; a network error
     can be retried.

   (Registering first cannot test the folder: `t3_project_create` on a
   missing folder answers only "The operation could not be completed.")
5. **Register.** `t3_project_create` with `workspaceRoot: <destination>`,
   `title: <name>`, `createWorkspaceRootIfMissing: false`. Then
   `t3_project_read` until `repositoryIdentity` is set, up to 5 reads a few
   seconds apart (T3 resolves it after creating the project).
   - Key matches: continue.
   - Another key, or still null for a folder step 4 found already there:
     stop with `checkout_conflict` and name the `projectId`. Do not delete
     the project: another caller may have adopted it meanwhile, and only a
     person can tell. A later run gets the same answer.
   - Still null after a clone: stop with `registration_unconfirmed`;
     retrying reads again.
   - "already registered": another caller got there first; go to step 2.
6. **Launch once.** Name the request `<orchestrator>-<task id>`.
   - First, `t3_thread_list` with `projectId` and
     `titleContains: "[<request>]"` (case-insensitive, so request names
     should differ by more than case). One match is this request's launch:
     use it and stop. Several: stop as `launch_unresolved`, launch nothing.
   - Otherwise `t3_thread_launch` with `projectId`, `message`, a `title`
     ending in ` [<request>]` (one line), and `clientRequestId: <request>`.
   - After an error or a lost reply, retry from the same MCP session where
     possible: T3 derives the thread id from the `clientRequestId` together
     with that session, so the same id from the same session cannot launch
     twice.

   **The limits.** From a new session (a reconnect, a restarted agent) only
   the title check stands between a retry and a second thread, and it sees
   only what T3 lists: not a launch still being created, not two callers
   checking at the same moment, and not an archived thread (`t3_thread_list`
   shows active threads only). So give each request one owner, and never
   retry a request whose thread may have been archived.

   The worktree base (`baseRef` is required with `type: "worktree"`):
   - Default branch known, from GitHub metadata the caller can read (a
     GitHub connector's `default_branch`) or, in a T3 thread, from
     `git ls-remote --symref <url> HEAD`:
     `{ type: "worktree", baseRef: "origin/<branch>", startFromOrigin: true }`.
   - Otherwise `{ type: "worktree", baseRef: "HEAD", startFromOrigin: true }`:
     the branch checked out in the project folder, which is also T3's own
     default for new worktrees. Right after a step 4 clone that is the
     default branch. For a project found in step 2 it is whatever that
     folder has checked out, so say so in the result.

   Never guess `origin/main`.

Only `access_denied`, `repository_not_found`, `checkout_conflict`,
`ambiguous_checkout`, `no_developer_folder` and a request for the wrong
machine go to the user.

**What the recipe cannot see.** MCP has no folder listing, so a checkout of
the repository under another folder name that T3 does not know is invisible
to it, and step 4 makes a second clone at `<developer folder>/<name>`. The
recipe prevents duplicates only among the projects T3 lists and at that one
destination. `t3-ensure-project` does search the developer folder by origin.

## `t3-ensure-project`

Installed on PATH by `modules/home/t3-ensure-project.nix`. It acts on the T3
environment of the machine it runs on.

```sh
t3-ensure-project ensure --repo <owner/name|URL> \
  [--request-id <id> (--objective <text> | --objective-file <path|->)] \
  [--title <text>] [--base-ref <ref>] \
  [--provider <instance> --model <slug>] \
  [--environment-id <id>] [--protocol ssh|https]
```

- Without an objective it makes sure the repository is checked out and
  registered, and reports `ready`.
- With one it also starts one thread, in a new worktree from
  `origin/<default branch>` (from `refs/remotes/origin/HEAD`, else
  `git ls-remote`, then fetched). `--base-ref` overrides it.
- `--request-id` (the caller's own task id) names the launch and is required
  with an objective. The same id with any different repository, objective,
  title, base, provider or model is refused as `request_conflict`.
- `--title` must be one line: T3 0.1.16's launch handler stores
  `firstLineTitle(title)`, which would drop the marker at the end.
- `--objective-file -` reads stdin; the objective reaches T3 on stdin, never
  in a command line.

In order:

1. A request id already recorded as launched returns its thread. Nothing
   else runs.
2. A lock per repository (waiting up to 15 minutes) serializes callers.
3. The checkout is found among the developer folder's direct children by
   origin, skipping linked worktrees and hidden folders (except one named
   after the repository, such as `.github`). Otherwise
   `<developer folder>/<name>`:
   - a symlink, file, non-git folder, other origin, or a path that cannot be
     inspected: `checkout_conflict`, nothing changed;
   - missing or empty: `git ls-remote` proves access, then it clones into a
     new staging folder it creates beside the destination (never one that
     existed) and renames it into place. A failed clone removes only that
     staging folder.
4. It re-reads the origin, runs `t3 project add`, and confirms with up to 5
   read-only `t3 thread list` lookups.
5. It launches once, with the request recorded at each step:
   - **claimed**, then **submitting** (written before `t3 thread start`
     runs), then **launched** with the thread id.
   - The title ends in the request's marker, `[t3e-<16 hex>]`, derived from
     the request id. It is how the thread is found again.
   - A refusal T3 makes before creating a thread (no matching project, "No
     thread was created", project not found) reopens the request: retrying
     launches once.
   - Any other failure (timeout, unreachable server, lost reply) may have
     created a thread. It looks for the marker up to 5 times. One match is
     adopted; none is `launch_unresolved`. It never submits that request
     again. A later run with the same id looks again and adopts the thread
     once T3 lists it.

One JSON object is printed:

```json
{
  "status": "launched",
  "ok": true,
  "needsUser": false,
  "detail": "launched a thread in the project",
  "remediation": null,
  "repository": { "canonicalKey": "github.com/owner/name", "owner": "owner", "name": "name", "cloneUrl": "git@github.com:owner/name.git" },
  "environmentId": "…",
  "checkout": { "path": "…/name", "action": "reused | cloned", "dirty": false, "originKey": "github.com/owner/name" },
  "project": { "workspaceRoot": "…/name", "registration": "existing | created | unarchived", "projectId": "… or null" },
  "launch": { "requestId": "…", "threadId": "… or null", "title": "… [t3e-…]", "baseRef": "origin/main", "workspaceRoot": "…", "action": "launched | reused | adopted | unresolved" },
  "warnings": []
}
```

| Status | Exit | Meaning |
| --- | --- | --- |
| `ready`, `launched`, `already_launched` | 0 | Done. |
| `access_denied`, `repository_not_found` | 3 | These credentials cannot read the repository. The tool never changes credentials. |
| `checkout_conflict`, `ambiguous_checkout` | 3 | Something else is at the destination, or several checkouts match. Nothing was changed. |
| `wrong_environment`, `request_conflict` | 3 | Another machine, or a request id reused with other parameters. |
| `launch_unresolved` | 3 | A launch was submitted and no thread, or more than one, with its marker can be seen. Rerunning adopts it once T3 lists it; only if T3 has none should a person launch with a new request id. |
| `network_unavailable`, `clone_failed`, `t3_unavailable`, `registration_unconfirmed`, `launch_failed`, `busy` | 1 | Retry with the same arguments. |
| `invalid_request` | 1 | Not a GitHub repository, or an objective without `--request-id`. Nothing ran. |
| (bad arguments) | 2 | Usage error. |

State is in `~/.local/state/t3-ensure-project`: `locks/` (one file per
repository) and `launches/` (one record per request, with a digest of the
request, never the objective).

### What it will not do, and what it cannot prove

- It never overwrites, resets, cleans or deletes a checkout, creates a
  GitHub repository, or changes a remote, credential or permission. It never
  writes T3's database: it uses `t3 project add`, `t3 thread list` and
  `t3 thread start`.
- At most one launch per request id holds as long as the ledger survives and
  the request is not renamed in T3 before it is reconciled. Renaming the
  thread or deleting the record can leave a launch unresolved; it is never
  repeated silently.
- `t3 thread start` takes no `clientRequestId` (T3 0.1.16), so T3's own
  launch idempotency is out of reach from a shell; the ledger and marker
  stand in for it.
- It sees projects only by path (the CLI has no project listing), and acts
  only on the machine it runs on.

## Verified on 2026-12-14

Against the live T3 0.1.16 server, with a scratch developer folder and a
public repository whose default branch is `master`:

- `t3-ensure-project`:
  - nix-config: `ready`, `reused`/`existing`.
  - Onboarding: `ready`, `cloned`/`created`.
  - A base that does not exist: T3 answered "… No thread was created …",
    the result was `launch_failed`, the record went back to `claimed`, and
    no thread was made.
  - Launch: `launched` from `origin/master`, title ending in its marker. The
    repeat: `already_launched` in under a second. The same id with another
    base: `request_conflict`.
  - Record forced back to `submitting` with no thread id (a crash after T3
    created the thread): `already_launched`, `adopted`, same thread.
  - `t3 thread start` failing with an unknown error and creating nothing:
    `launch_unresolved`, and still `launch_unresolved` with the real `t3`
    afterwards. The project ended with exactly one thread.
- MCP recipe:
  - `t3_project_clone` refuses a non-empty folder ("Destination path already
    exists and is not empty.") and clones with an SSH `remoteUrl`.
  - `t3_project_create` on a missing folder gives only "The operation could
    not be completed."
  - `t3_thread_launch` rejects `type: "worktree"` without `baseRef`.
  - `baseRef: "HEAD"` started the worktree from the folder's checked-out
    branch (`test`), not the default branch.

The scratch project, its threads, worktrees and clones were removed.
