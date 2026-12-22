# pstack under T3 Code

Decision record, 2026-12-12. Status: accepted.

## Context

Engineering work routes through Lauren Tan's pstack playbooks (see
[pstack playbooks](../ai/README.md#pstack-playbooks)). The installed tree is
upstream's generated Claude Code harness. Its playbooks and skills name Cursor
constructs: `Task` subagents, Projects, cloud agents, `/loop`, Automations,
the todolist, transcript paths. The Claude Code mapping that ships with that
tree translates those constructs to Claude Code's own tools. It does not
translate them to T3 Code's tools: `delegate_task`, child delivery through
`next`, PR watches, `schedule_task`, `t3_thread_*`. Agents here run mostly
inside T3 Code, with both the Claude and the Codex provider.

pmwoz's [t3-pstack](https://github.com/pmwoz/t3-pstack) is a maintained port
of the same skills for T3 Code. Its `pins.json` maps every installed file back
to a cursor/plugins commit. At the pinned port commit, that is the commit this
repository already pins, `aa9d1dfe`. Its `drift.json` names each file the port
changed. Its adapter, `skills/poteto-mode/references/t3-adapter.md`, maps
every Cursor construct to T3 Code for both providers, and it follows T3 Code
releases (for example t3-pstack #133: launch wakes, steer reads, read-only
subagents).

## Decision

1. **Install the port as a second read-only root, used only under T3 Code.**
   The flake input `t3-pstack-src` pins one t3-pstack commit. Its
   `plugins/pstack` is linked at `~/.config/nix-config/ai/t3-pstack/` without
   `hooks/`, `.claude-plugin/` or `.codex-plugin/`. Nothing from it is
   registered as a plugin, nothing is run, and no setup is performed. Outside
   T3 Code, the route keeps upstream's tree at `~/.config/nix-config/ai/pstack/`
   unchanged.
2. **Use pmwoz's mappings as written.** This repository keeps no copy of the
   T3 mappings. An agent reads the adapter's section for a Cursor construct when
   a step names one it cannot map from T3 Code's own tools. Codex reads it in
   `sed -n` windows of at most 60 lines, because one read of the 54.6 KB file is
   truncated in Codex. Until 2026-12-21 the lead read the whole adapter before
   every engineering task, however small. That spent about 14,000 tokens on
   mappings most tasks never use, and T3 Code injects its own orchestration
   instructions, which the adapter itself ranks first.
3. **A short bridge sets precedence.** In order: managed security and
   privacy; local role, model and delegation choices; the route's goal,
   cancel and proof rules; the adapter; the playbooks. The bridge also names
   the adapter steps that never apply on this Mac:
   - the adapter's "A broken mapping" pull request upstream: a wrong or
     missing mapping is reported in the reply instead;
   - the `~/.agents/pstack-models.md` model file and `setup-pstack`: the
     owner's global instructions choose models and workers;
   - logs under `~/.pstack/store`, unless the task asks for them;
   - running `scripts/watch-pr` or `worktree-audit.sh`;
   - writing user skills to `~/.claude` or `~/.agents`, which Nix declares;
   - poteto-mode's `worker.md` kickoff line in briefs, because its rules claim
     to outrank the brief that carries them.
4. **A build-time contract.** A build fails when:
   - the port's upstream commit differs from the `pstack-src` rev;
   - a file outside `drift.json` is not byte-identical to cursor/plugins;
   - a drift file is not one of the reviewed hashes, or the port's
     generated `agents/openai.yaml` files are not all one reviewed text;
   - a mapped upstream file is missing from the port, even when declared as
     drift, or the `pins.json` map differs from the reviewed one;
   - an excluded path is present;
   - a 60-line window of the adapter exceeds 32 KiB.

   The port moves only by name. `nixup t3-pstack pstack` moves both pins
   together; `nixup t3-pstack` alone refuses a port pin whose upstream
   commit differs from `pstack-src`, and `nixup pstack` alone never moves
   past the commit the port pins.

## Alternatives rejected

- **Writing our own T3 mapping into the route.** It would be a second copy
  of pmwoz's adapter. It would drift with every T3 Code release that the port
  tracks, and nothing would detect that drift.
- **Installing the port as a plugin from its marketplace.** That registers a
  SessionStart hook. It also lists about 60 `pstack:*` skills in every picker,
  and `setup-pstack` writes a model file outside Nix. Each of those conflicts
  with the declarative configuration and with the managed hook policy.
- **Reading the adapter over upstream's tree.** The adapter assumes the
  port's layout: the team-kit skills ship in `skills/`, and the port's drift
  files are present.

## Consequences

- Both roots describe the same cursor/plugins commit, so a playbook name
  routes to the same text on either root, except for the reviewed drift.
- Upstream's Claude Code tree does not ship Cursor's team-kit skills
  (`deslop`, `control-ui`, `control-cli`). The port does, with their licence,
  so the route reads them from the T3 root on either root.
- The adapter is third-party text ranked above the playbooks. The route's
  precedence list and its never-list hold it below the owner's rules.
  The adapter itself says that T3 Code's injected instructions win over it.
- Updating means two reviewed pins that move together: pmwoz decides when a
  new cursor/plugins commit is adopted, and `nixup t3-pstack pstack` follows
  it. Upstream commits the port has not adopted yet wait.
