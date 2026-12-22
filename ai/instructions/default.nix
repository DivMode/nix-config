# The one canonical global instruction document, and the checks that keep it
# honest.
#
# Three tracked sources, one rendered document, three destinations:
#
#   global.md        ─┐                     ┌─ ~/.claude/CLAUDE.md
#   orchestration.md ─┼─→ document (text) ──┼─ ~/.codex/AGENTS.md
#   playbooks.md     ─┘                     └─ ~/.gemini/{AGENTS,GEMINI}.md (agy, split)
#
# Each client loads its file automatically for every project — Claude Code as
# user memory, Codex as global user instructions under $CODEX_HOME, agy as its
# two global rule files. None is read by remote workers, which is why the
# policy says so itself.
#
# The document is composed at EVALUATION time with `readFile` rather than built
# as a derivation and handed to both consumers. That is not a stylistic choice:
# `programs.claude-code.context` is typed `either lines path` and branches on
# `lib.isPath`, which is FALSE for a derivation. Passing one therefore takes the
# `.text` branch, where `home.file.<name>.text` is `nullOr lines` and rejects
# it outright:
#
#   error: A definition for option `…CLAUDE.md".text' is not of type
#   `null or strings concatenated with "\n"'
#
# Measured against the pinned home-manager, not assumed — it fails loudly at
# evaluation rather than writing a store path as the file's content. A plain
# string takes the `lines` branch in both clients.
{
  pkgs,
  lib ? pkgs.lib,
}:
let
  # Behaviour, taste, and machine rules. Owner-edited prose.
  global = builtins.readFile ./global.md;

  # How agents coordinate with each other. Kept separate because it has a
  # different author, a different review cadence, and a line budget: it is
  # loaded into every session of every project, so it stays short.
  orchestration = builtins.readFile ./orchestration.md;

  # When and how agents use the pinned pstack playbooks (ai/skills/pstack is
  # the route; ai/pstack pins and checks the upstream tree and, for T3 Code,
  # pmwoz's port with its adapter). Its own source and
  # line budget: it is always loaded, so it stays a trigger and a precedence
  # rule, and the route itself loads only on demand.
  playbooks = builtins.readFile ./playbooks.md;

  text = global + "\n" + orchestration + "\n" + playbooks;

  # For review and for the tests below. NOT what the clients are given; see the
  # comment above.
  document = pkgs.writeText "agent-instructions.md" text;

  # The third consumer: Google's Antigravity CLI (`agy`, Gemini 4 Neon). Its
  # global rules are ~/.gemini/AGENTS.md and ~/.gemini/GEMINI.md, always on,
  # no frontmatter (agy 1.5.21's builtin agy-customizations docs and
  # changelog). They are the only rule files T3 Code carries into the private
  # agy home it gives each Antigravity thread (`antigravityUserConfigFiles` in
  # its bundle: AGENTS.md, GEMINI.md, config/skills.json,
  # config/mcp_config.json), so ~/.gemini/config/rules/ would reach the CLI
  # but not T3's Neon workers.
  #
  # agy cuts each rule file at 24,000 bytes on a line boundary, silently, and
  # the document is larger (39 KB on 2026-12-21). So it is split at its `## `
  # headings into at most two parts, in order, one per file. A document that
  # needs a third part has nowhere to go and fails evaluation instead of
  # being cut.
  agyRuleLimit = 24000;
  agyRules =
    let
      sections =
        let
          parts = lib.splitString "\n## " text;
        in
        [ (builtins.head parts) ] ++ map (part: "\n## " + part) (builtins.tail parts);
      pack =
        chunks: section:
        let
          last = lib.last chunks;
        in
        if chunks != [ ] && builtins.stringLength (last + section) <= agyRuleLimit then
          lib.init chunks ++ [ (last + section) ]
        else
          chunks ++ [ section ];
      packed = builtins.foldl' pack [ ] sections;
      oversized = builtins.filter (chunk: builtins.stringLength chunk > agyRuleLimit) packed;
    in
    if oversized != [ ] || builtins.length packed > 2 then
      throw ''
        ai/instructions: agy takes the policy as at most two rule files
        (~/.gemini/AGENTS.md and ~/.gemini/GEMINI.md) of ${toString agyRuleLimit}
        bytes each, and the document no longer fits: it packs into
        ${toString (builtins.length packed)} parts at its `## ` headings. Shorten it.
      ''
    else
      packed;

  # agy's rule files carry the canonical document and nothing else: at most
  # two, in order they are `text` byte for byte, and none is over agy's limit.
  agyRulesMatchCanonical =
    rules:
    rules != [ ]
    && builtins.length rules <= 2
    && builtins.all (rule: rule != null && builtins.stringLength rule <= agyRuleLimit) rules
    && builtins.concatStringsSep "" rules == text;

  # The rule both consumers are held to, as a function so that the assertion in
  # modules/home/ai and the regression test below exercise the SAME predicate
  # rather than two restatements of it that can drift apart.
  #
  # Each consumer must equal `text` — the canonical value — and not merely equal
  # the other one. That distinction is the whole point. Mutual equality is
  # satisfied by an IDENTICAL wrong edit to both consumers: give each of them
  # `"preamble" + text` and the two files still match each other, the rendered
  # document is still exactly its tracked sources, and every check that
  # existed before this one passes while both clients are handed a policy that
  # is not the canonical document.
  consumersMatchCanonical =
    {
      claudeText,
      codexText,
    }:
    claudeText != null && codexText != null && claudeText == text && codexText == text;

  # Drift shapes for the test below: a client-specific preamble, which is the
  # edit the post-merge review actually described, and an appended line, which
  # is the same mistake from the other end.
  preambleDrift = "# Claude-specific preamble.\n\n" + text;
  appendedDrift = text + "\n# Appended after the canonical document.\n";

  # A Nix function cannot be called from the test's shell, so the predicate is
  # applied here and only its verdicts cross into the derivation.
  verdict = pair: if consumersMatchCanonical pair then "match" else "drift";

  # Some rules are binding only because of WHERE they sit. A rule moved out of
  # the numbered list into the surrounding commentary keeps every word and
  # loses its force, and the whole-document check below cannot see that: it
  # matches the text wherever it appears. These phrases must additionally be
  # found inside a named section of orchestration.md.
  #
  # Pin merge authority, role overrides, T3 and other clients' defaults,
  # Fast opt-in and independent review to their respective sections.
  sectionPhrases = {
    "## Roles" = [
      "Keep informational questions read-only."
      "Merge requested changes without asking again. Honor explicit holds and PR-only requests."
      "Merge only the reviewed head after verification, required checks, repository approvals and branch protections pass."
      "**The user's latest explicit choice overrides defaults only for the role and work named.**"
      "Honor the model, effort and tier requested. Naming an implementer never selects the reviewer."
      "\"Opus\" means `opus-delegate` and \"Neon\" means `neon-delegate`."
      "In T3 Code, new leads and implementation default to Claude Opus 5.6 `xhigh`."
      "T3 reviews default to Gemini 4 Neon `high`. Preserve saved custom choices."
      "Outside T3, \"Codex\", \"sub-agents\" or no instruction means `codex-delegate` (GPT-6.3 Astra only, `high` by default)."
      "Outside T3, choose `medium` only for simple, well-specified, low-risk tasks. Codex reviews there always use `high`."
      "Fast is off by default. Enable it only on explicit request and keep it on until turned off or the session ends."
    ];
    "## Binding rules" = [
      "In T3 Code use `delegate_task` with these defaults."
      "These T3 rules, the fallback below included, take precedence over skill defaults."
      "Workers use `target: { providerInstanceId: \"claudeAgent\", model: \"claude-opus-5-6\", options: { effort: \"xhigh\" } }`."
      "Reviews use `role: \"review\", target: { providerInstanceId: \"antigravity\", model: \"gemini-4-neon\", options: { thought_level: \"high\" } }`."
      "Use `serviceTier: \"priority\"` only in Fast mode."
      "Never use Sol or bypass guards in T3."
      "Check the target and model that ran (T3: `executedModel`); stop on a mismatch."
      "`-m gpt-6.3-astra -c 'model_reasoning_effort=\"high\"'` and add `-c 'service_tier=\"fast\"'` only in Fast mode."
      "For Codex, set `reasoningEffort` or `model_reasoning_effort` to the chosen effort on starts, resumes and reviews."
      "**Out of usage never stops work**: a usage limit or an unavailable provider, effort or tier sends the"
      "same brief at once to the next with usage, named choice included. Reviews: Neon, Astra `high`, Opus."
      "Workers: Opus, Astra `xhigh`, Neon; outside T3 Astra, Opus, Neon. Start at the chosen one; wrap once, skip failures. None left: report it, do the rest."
      "**Reconcile before you open.**"
      "**Implementation and review stay separate**"
      "**Implementation workers do not self-approve**"
      "**An independent review is mandatory** after implementation and before"
      "merging or reporting the work complete. Unless the user names another reviewer,"
      "use a fresh Neon reviewer in T3 and a fresh Codex reviewer through `codex-delegate` elsewhere. Rule 1 fallback applies."
      "The coordinator starts a fresh read-only review of the final diff after the last edit."
      "Give it the actual diff and the original requirement."
      "The review applies to all implementation work, whoever implemented it."
      "Include new untracked files."
      "Workers return edits unreviewed. Start a fresh review after any further edit."
      "**Never open a Claude session solely to watch another one.**"
      "Keep writes in scope. Only for authorized changes, record outcomes there and commit and push completed work."
      "Never stop with work only on this Mac. Workers push a named branch, no PR;"
    ];
  };

  # Every rule the orchestration policy exists to carry, expressed as a string
  # that must survive editing. A rule can be reworded freely; deleting one
  # fails the build, which is the point — these were asked for explicitly and
  # must not be lost to a tidy-up. The section-placed phrases above are folded
  # in here so they inherit the whole-document check and the one-line guard
  # rather than restating either.
  requiredPhrases = builtins.concatLists (builtins.attrValues sectionPhrases) ++ [
    # Where this document is loaded — and, just as binding, where it is not.
    "Codex reads it as global user instructions from `$CODEX_HOME/AGENTS.md`"
    "Claude Code reads it as user memory from `~/.claude/CLAUDE.md`"
    "**Remote workers read none of these files**"

    # Roles.
    "**GitHub** is the durable source of truth."

    # Client-native worker ownership and continuity.
    "**Use the current client's native tools.**"
    "**List, then reuse, then create.**"
    "**Protect personal terminal sessions.**"
    "**Interrupting the coordinator does not stop the workers.**"
    "**re-list the sessions and resume following the same named worker**"
    "current worker status is the authority."
    "Resume the worker that owns the task before creating another."

    # Model routing. A worker's model is chosen for its piece, the
    # coordinator's own model included (owner, 2026-12-03, replacing the
    # 2026-10-09 ban on the coordinator's model). The Fable rule is the one most
    # likely to be softened by a well-meaning reword, so both halves of it are
    # pinned (owner, 2026-11-19: Fable whenever a piece needs it, never Fable at
    # max).
    "**Each worker runs the model its piece needs, the coordinator's own model included;**"
    "a fresh context, not a different model, gives a reviewer its independence."
    "**Fable runs whenever the coordinator judges a piece needs it, at the effort that piece needs, and never at `max`.**"
    "`max` runs only after `high` has visibly failed on that piece;"

    # The second half of each reviewer/monitor rule; the first half of each is
    # in `sectionPhrases` above. Both halves are pinned because either one
    # alone survives an edit that inverts the rule. "Implementation and review
    # stay separate" without "do not self-approve" still lets a worker approve
    # itself so long as somebody else also looked. Mandatory review
    # without "not a substitute" turns its verdict into the merge decision.
    # A ban on monitoring sessions without the mechanism that replaces them
    # leaves a coordinator no way to see progress at all, which is how the
    # banned session gets opened again.
    "Its verdict is **evidence for the coordinator, not a substitute for its review and merge decision**."
    "Routine progress comes from the client's own"
    "status and wait tools for the worker that owns the work."
    "**closed immediately afterwards**."

    # Signalling (issue #270): the rule, and the half that keeps its own
    # tests from repeating the incident.
    "**Never signal what your own command did not start.**"
    "- Never test process-termination code against the live machine. A target that"

    # Visual work (owner, 2026-12-21): Claude Opus 5.6 keeps it simple unless
    # asked. The quoted line is the one Anthropic's Opus 5.6 prompting guide
    # gives for the message that asks for the work, so a brief carries it.
    "3D scenes, animations, games, web pages and illustrations should look finished,"
    "`Make visuals look better.`"

    # Everything else that was asked for explicitly.
    "**Checkpoint durably.**"
    "**This machine is declarative.**"
    "**Work in the intended checkout.**"
    "**No hidden fleets.**"
    "**A more specific instruction file wins on its own ground.**"

    # The pstack playbooks: automatic routing, their rank (and the T3
    # adapter's) below every rule here, the T3 root, the limits on children,
    # and goals only on an explicit request.
    "**Engineering work starts with pstack.** Before the first change on real"
    "**Route real engineering work without being asked.**"
    "**Playbooks rank last.** This document, the caller's brief and the"
    "repository's own rules outrank every playbook and T3 adapter step. A step"
    "(under T3 Code, pmwoz's port at `~/.config/nix-config/ai/t3-pstack/`)."
    "**Delegated children** follow the playbook their brief names, inside the"
    "**Goals only on an explicit durable request.**"
  ];

  # One phrase per line. Every phrase is therefore a SINGLE line of the policy,
  # matched as a fixed string against a single line of the document.
  #
  # Enforced, not merely stated: a phrase containing a newline would split into
  # two independent greps that each pass on weaker text than the phrase was
  # written to pin. That degrades silently, so it throws instead. A tab is
  # rejected for the same reason — it is the field separator of the section
  # file below, and one inside a phrase would truncate the phrase to whatever
  # precedes it.
  unsafePhrases = builtins.filter (
    phrase: lib.hasInfix "\n" phrase || lib.hasInfix "\t" phrase
  ) requiredPhrases;

  checkedPhrases =
    if unsafePhrases != [ ] then
      throw ''
        ai/instructions: a required phrase spans more than one line or contains a
        tab, which would silently weaken the check into two independent matches.
        Split it into one entry per line, or shorten it to a single line of the
        policy:
        ${builtins.concatStringsSep "\n" unsafePhrases}
      ''
    else
      requiredPhrases;

  requiredPhrasesFile = pkgs.writeText "agent-instructions-required-phrases" (
    builtins.concatStringsSep "\n" checkedPhrases + "\n"
  );

  # `<section heading>\t<phrase>`, one pair per line. Guarded by the same throw:
  # `checkedPhrases` is forced here, so a phrase carrying a tab or a newline
  # cannot reach this file whichever list it was written into.
  sectionPhrasesFile = builtins.deepSeq checkedPhrases (
    pkgs.writeText "agent-instructions-section-phrases" (
      lib.concatStrings (
        lib.mapAttrsToList (
          section: phrases: lib.concatMapStrings (phrase: "${section}\t${phrase}\n") phrases
        ) sectionPhrases
      )
    )
  );

  maxOrchestrationLines = 150;
  maxPlaybooksLines = 30;

  tests =
    pkgs.runCommand "agent-instructions-tests"
      {
        inherit document;
        globalSource = ./global.md;
        orchestrationSource = ./orchestration.md;
        playbooksSource = ./playbooks.md;

        # One verdict per scenario. The pair is what the two Home Manager
        # consumers would be given; the answer is what the assertion makes
        # of it.
        verdictCanonical = verdict {
          claudeText = text;
          codexText = text;
        };
        verdictBothPreamble = verdict {
          claudeText = preambleDrift;
          codexText = preambleDrift;
        };
        verdictBothAppended = verdict {
          claudeText = appendedDrift;
          codexText = appendedDrift;
        };
        verdictClaudeOnly = verdict {
          claudeText = preambleDrift;
          codexText = text;
        };
        verdictCodexOnly = verdict {
          claudeText = text;
          codexText = preambleDrift;
        };
        verdictMissing = verdict {
          claudeText = null;
          codexText = null;
        };
      }
      ''
        fail() { echo "agent-instructions: $*" >&2; exit 1; }

        # The rendered document is exactly its three tracked sources, in order.
        # This is what makes "one canonical source" a checked claim rather than
        # a convention: nothing can be appended to the rendered file that is not
        # in a source file.
        cat "$globalSource" > expected
        printf '\n' >> expected
        cat "$orchestrationSource" >> expected
        printf '\n' >> expected
        cat "$playbooksSource" >> expected
        cmp -s expected "$document" \
          || fail "the rendered document is not global.md, orchestration.md and playbooks.md in order"

        lines=$(wc -l < "$playbooksSource")
        [ "$lines" -le ${toString maxPlaybooksLines} ] \
          || fail "playbooks.md is $lines lines, over the ${toString maxPlaybooksLines}-line budget"

        # The policy is loaded into every session of every project, so its size
        # is a per-prompt tax on everything. Keep it a policy, not a manual.
        lines=$(wc -l < "$orchestrationSource")
        [ "$lines" -le ${toString maxOrchestrationLines} ] \
          || fail "orchestration.md is $lines lines, over the ${toString maxOrchestrationLines}-line budget"

        # Fixed strings, not patterns, and matched against the whole rendered
        # document so a rule moved between the sources still counts.
        while IFS= read -r phrase; do
          [ -n "$phrase" ] || continue
          grep -qF -- "$phrase" "$document" \
            || fail "missing binding rule text: $phrase"
        done < ${requiredPhrasesFile}

        # Where a rule sits is part of what it means. The check above passes on
        # a rule reworded into the commentary above the numbered list, which
        # reads as background rather than an obligation; this one does not.
        # Sections run from their `## ` heading to the next one.
        while IFS="$(printf '\t')" read -r section phrase; do
          [ -n "$phrase" ] || continue
          awk -v want="$section" '
            /^## / { inside = ($0 == want); next }
            inside { print }
          ' "$orchestrationSource" > section-body
          [ -s section-body ] \
            || fail "orchestration.md has no \"$section\" section to place rules in"
          grep -qF -- "$phrase" section-body \
            || fail "rule text is outside the \"$section\" section: $phrase"
        done < ${sectionPhrasesFile}

        # The consumer rule, case by case. This is a regression test for the
        # predicate; the assertion in modules/home/ai is what applies it to the
        # real `home.file` entries, and it fires during `darwin-rebuild` and
        # `nix eval .#darwinConfigurations.<host>.system`.
        [ "$verdictCanonical" = match ] \
          || fail "the canonical document was rejected for both consumers; every rebuild would fail"

        # THE gap this test exists for. Both consumers drift by the SAME bytes,
        # so they still equal each other: the mutual-equality rule alone passes
        # this, and the canonical rule must not.
        [ "$verdictBothPreamble" = drift ] \
          || fail "an identical client-specific preamble on BOTH consumers was accepted as canonical"
        [ "$verdictBothAppended" = drift ] \
          || fail "an identical appended line on BOTH consumers was accepted as canonical"

        # One-sided drift, checked here too so this rule stands on its own
        # rather than leaning on the mutual-equality assertion beside it.
        [ "$verdictClaudeOnly" = drift ] \
          || fail "a preamble on ~/.claude/CLAUDE.md alone was accepted as canonical"
        [ "$verdictCodexOnly" = drift ] \
          || fail "a preamble on ~/.codex/AGENTS.md alone was accepted as canonical"

        # `programs.claude-code.context = ""` writes no CLAUDE.md at all, which
        # leaves `.text` null. Absent is not canonical.
        [ "$verdictMissing" = drift ] \
          || fail "a consumer with no content at all was accepted as canonical"

        touch "$out"
      '';
in
{
  inherit
    text
    document
    consumersMatchCanonical
    agyRules
    agyRulesMatchCanonical
    tests
    ;
}
