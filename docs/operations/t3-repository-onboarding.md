# Repository onboarding for T3 launches

How a caller gets a GitHub repository into this Mac's T3 Code environment and
starts work there, with nobody adding a folder in T3's UI. The decision and
its limits are in [ADR 0001](../adr/0001-t3-repository-onboarding.md).
Checked against T3 Code 0.1.16 on 2026-12-14.

There are two surfaces. Which one a caller has decides which one it uses:

| Caller | What it can call | Use |
| --- | --- | --- |
| ChatGPT, Dot, any orchestrator on T3's MCP connector | T3's own MCP tools only | [The MCP recipe](#the-mcp-recipe) |
| A T3 thread (it has the `t3_*` tools) | T3's MCP tools and a shell | The MCP recipe: `t3_thread_launch`'s own `clientRequestId` makes the launch idempotent |
| Claude Code or Codex outside T3, a script or scheduled job on this Mac | A shell, no `t3_*` tools | [`t3-ensure-project`](#t3-ensure-project) |

**ChatGPT cannot call `t3-ensure-project`.** The connector's tool catalog is
T3's code. This repository cannot add a tool to it, and MCP servers
configured for T3's agents are not exposed through it. An orchestrator could
start a T3 thread that runs the command, but that thread spends agent tokens
on what the recipe does in a few tool calls. Use the recipe.

## The MCP recipe

Every step uses an existing T3 tool. Only steps 4 and 5 write anything, and
only when step 2 finds no project.

1. **Normalize the repository.** Turn the input into `owner/name`, then build
   the key `github.com/<owner>/<name>` in lower case. Accepted inputs are
   `owner/name`, `https://github.com/owner/name(.git)`,
   `git@github.com:owner/name(.git)` and `ssh://git@github.com/owner/name`.
   Drop any credentials found in a URL.
2. **Find the project.** Call `t3_project_list` with `limit: 100` (and
   `environmentId` for another machine; omit it for the connector's own).
   Pass each `nextCursor` back as `cursor` until it is null. Keep the projects
   whose `repositoryIdentity.canonicalKey` equals the key. Pages can shift, so
   when nothing matches, list once more from the start before onboarding.
   - One match: use its `id`, and go to step 6.
   - Several matches: use the one whose `workspaceRoot` ends in `/<name>`. If
     none does, stop with `ambiguous_checkout` and list the matches.
   - None: continue.
3. **Pick the folder.** The developer folder is the parent of the
   `workspaceRoot` of the project whose canonical key ends in `/nix-config`
   (whoever owns the target repository). It is the same folder T3's Add
   Project dialog opens in; T3 does not report that setting over MCP. If no
   such project exists in that environment, stop with `no_developer_folder`:
   that machine is not set up by this repository. If several do, stop with
   `no_developer_folder` too, and list them. The destination is
   `<developer folder>/<name>`.
4. **Clone only into a new or empty folder.** Call `t3_project_clone` with
   `repository: "<owner>/<name>"`, `provider: "github"`,
   `destinationPath: <destination>` and the same `environmentId`. T3 refuses
   a non-empty folder, so nothing is ever overwritten. When it refuses
   because the folder exists, go on to step 5 with that folder. Step 5's
   check decides whether it is this repository. Any other clone error is the
   result: an authentication or "repository not found" error needs a person,
   and a network error can be retried.
5. **Register.** Call `t3_project_create` with
   `workspaceRoot: <destination>`, `title: <name>`,
   `createWorkspaceRootIfMissing: false` and the same `environmentId`.
   - "already registered" is a lost earlier reply: list again (step 2).
   - Then call `t3_project_read` with the new `id`. `repositoryIdentity` can
     be null at first, because T3 resolves it after creating the project.
     Read again up to 5 times, a few seconds apart.
   - If the key matches, continue.
   - If the identity is a different repository, the folder held another
     checkout. Call `t3_project_delete` on the project created a moment ago:
     it has no threads, and deleting it removes nothing on disk. Then stop
     with `checkout_conflict`.
   - If it is still null after the retries:
     - When step 4 found the folder already there, it is not a GitHub
       checkout. Delete the project created a moment ago, as above, and stop
       with `checkout_conflict`.
     - When step 4 cloned it, stop with `registration_unconfirmed` and do
       not launch. Retrying later reads the identity again.
6. **Launch once.** Call `t3_thread_launch` with:
   - `projectId`, `title` and `message` (the objective).
   - `workspaceStrategy: { type: "worktree", baseRef: "origin/<default branch>", startFromOrigin: true }`.
     If the default branch is not known, `origin/main`; T3 reports a missing
     ref.
   - A `clientRequestId` that names this one request, such as
     `<orchestrator>-<task id>`.

   Reusing the same `clientRequestId` after an error or a lost reply returns
   the same thread; T3 makes the thread id from it. A new id is a new launch.

Ask the user only for `access_denied`, `repository_not_found`,
`checkout_conflict`, `ambiguous_checkout`, or a request aimed at the wrong
machine. Cloning, registering and the retries are routine.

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

- Without an objective, it makes sure the repository is checked out and
  registered, and reports `ready`.
- With one, it also starts one thread, in a new worktree from
  `origin/<default branch>` (fetched first). `--base-ref` overrides the base.
- `--request-id` names the launch and is required with an objective. Use the
  caller's own task id: repeating it never launches twice, and a new id runs
  the same objective again. There is no derived default, because one would
  never expire.
- `--environment-id` makes it refuse to act if this machine is a different
  T3 environment.
- `--objective-file -` reads the objective from stdin. The objective goes to
  T3 on stdin too, never in a command line.

What it does, in order:

1. If this request id has already launched a thread, it returns that thread
   and stops. Nothing else runs.
2. It takes a lock on the repository, waiting up to 15 minutes, so
   concurrent calls for the same repository run one after another.
3. It finds the checkout among the developer folder's direct children by the
   origin's key, not by the folder's name. It skips linked worktrees and
   hidden folders, such as an interrupted clone's staging folder, except a
   folder named after the repository itself (`.github`). If there is
   none, it uses `<developer folder>/<name>`:
   - A symlink, a file, a non-empty folder that is not a git checkout, or a
     checkout with another origin: it reports `checkout_conflict` and changes
     nothing.
   - Missing or empty: it checks access with `git ls-remote`, clones beside
     the destination and renames the clone into place. It uses this Mac's own
     git credentials and transport, over SSH by default.
4. It re-reads the origin, runs `t3 project add` (create, unarchive, or
   "already exists"), and then confirms with a read-only `t3 thread list`,
   retrying up to 5 times.
5. It launches with `t3 thread start` and records the thread id against the
   request id.
   - If it died before recording the id, the next call looks for a thread
     with the same title created after the claim that no other request has
     recorded. If exactly one exists, it adopts that thread.
   - If none exists, it launches. If several exist, it launches nothing and
     reports `launch_failed` so someone can look. A thread made by hand with
     the same title in that window can still be mistaken for it.

It prints one JSON object:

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
  "launch": { "requestId": "…", "threadId": "…", "title": "…", "baseRef": "origin/main", "workspaceRoot": "…", "action": "launched | reused" },
  "warnings": []
}
```

| Status | Exit | Meaning |
| --- | --- | --- |
| `ready`, `launched`, `already_launched` | 0 | Done. |
| `access_denied`, `repository_not_found` | 3 | These credentials cannot read the repository. A person grants access; the tool never changes credentials. |
| `checkout_conflict`, `ambiguous_checkout` | 3 | Something else is at the destination, or several checkouts match. Nothing was changed. |
| `wrong_environment`, `request_conflict` | 3 | The request names another machine, or reuses a request id for another launch. |
| `network_unavailable`, `clone_failed`, `t3_unavailable`, `registration_unconfirmed`, `launch_failed`, `busy` | 1 | Retry. Every step is idempotent, and a clone that succeeded is reused. |
| `invalid_request` | 1 | Not a GitHub repository, or an objective without `--request-id`. Nothing ran. |
| (bad arguments) | 2 | Usage error. |

State lives in `~/.local/state/t3-ensure-project`:
- `locks/` holds one lock file per repository.
- `launches/` holds one record per request. A record keeps a digest of the
  objective, never its text.

Delete a record only to forget a launch on purpose.

### What it will not do

- It never overwrites, resets, cleans or deletes a checkout. It never creates
  a GitHub repository, and never changes a remote, a credential or a
  permission.
- It never writes T3's database. It only uses `t3 project add`,
  `t3 thread list` and `t3 thread start`.
- It cannot see a project registered for the same repository outside the
  developer folder: the T3 CLI has no project listing.
- It cannot act on another machine. Run it there, or use the MCP recipe with
  that `environmentId`.

## Verified on 2026-12-14

Run against the live T3 0.1.16 server:

- **Reuse.** For an already registered repository (nix-config), it found the
  checkout by origin, got "already exists" from T3, and returned `ready`. It
  did not clone, and made no network call.
- **Conflict.** A scratch folder holding a git repository with a different
  origin produced `checkout_conflict` (exit 3). Its files and origin were
  untouched.
- **Onboarding.** For an unregistered public repository, cloned over this
  Mac's SSH transport into a scratch developer folder:
  - It ran the clone, `t3 project add`, and confirmed the project. It
    returned `ready` with `registration: created` and the project id.
  - `t3_project_read` reported the same canonical key.
  - Repeating the call returned `reused` and `existing`.
- **Launch.** One launch, on the cheapest model with a one-word task:
  - T3 started the thread in a new worktree from `origin/master`, which is
    that repository's real default branch.
  - The identical call returned `already_launched` with the same thread in
    0.00 s.
  - After the ledger's thread id was erased, as if the process had died, the
    next call adopted the existing thread. The project still had exactly one
    thread.

The test project, its thread, its worktree and the clone were removed
afterwards.

These runs used the first build, which derived a request id when none was
given. The review round then made three changes, each covered by a unit
test:
- a launch requires `--request-id`;
- hidden folders are skipped;
- adoption ignores threads that other requests recorded.

The changed build was rerun live for reuse, a missing request id and a
hidden staging clone. Lost-reply adoption was not rerun live, because that
would need another launch.
