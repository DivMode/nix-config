#!/usr/bin/env bash
#
# Move the pinned inputs forward, then build and activate the result.
#
# BareDeck delivery (`baredeck-deliver --apply`) calls this same command with a
# tested tap revision. Other updates are explicit.
#
# You never edit a version by hand. `nix flake update` rewrites the lock; this
# script prints exactly what moved, builds it, pushes the bump to a branch,
# activates that commit, then lands it on main by PR and squash-merge.
#
# Typed as `nixup` — modules/home/default.nix aliases it, and arguments pass
# through — so nobody types this path:
#
#   nixup                    # rolling inputs and automatic pins
#   nixup pstack             # review upstream playbooks; moves only to t3-pstack's pin
#   nixup t3-pstack pstack   # move pmwoz's T3 port and pstack to the revision it pins
#   nixup codex              # ChatGPT/Codex: the cask definition, plus where the app stands
#   nixup gcx                # gcx: the release tag in flake.nix and the Go vendor hash
#   nixup go                 # Go toolchain for source-built Go programs (go-pin.json)
#   nixup cli-proxy          # upstream gateway and Manager Full source releases
#   nixup herdr              # Herdr: the llm-agents input that packages it
#   nixup baredeck           # BareDeck, the Stream Deck app: the DivMode Homebrew tap
#   nixup homebrew-cask      # any flake input by its name in flake.nix
#   nixup --dry-run          # move the versions and build, do not activate
#
# An application name is accepted wherever it is clearer than the input that
# carries it; the table in the argument parser below maps each to what moves.
# A name that is neither an application nor a flake input is refused with the
# list of both, rather than handed to nix to fail on.
#
# One kind of thing is pinned outside the lock, and this script moves it too,
# on a full run or by name: any input whose URL in flake.nix names a release
# TAG, which `nix flake update` alone never moves — the tag is rewritten to the
# latest GitHub release and the input re-locked (`gcx`, currently the only one).
# The Go toolchain those Go programs build with (modules/home/go.nix) is pinned
# in go-pin.json and moves first, so a tag never outruns the Go it needs.
# Gateway/dashboard source releases in cli-proxy-pin.json move on a full run
# or `nixup cli-proxy`; local patches and dependency hashes are checked by Nix.
# The pstack and t3-pstack revisions only move by name. Alchemy follows the projects' release.
#
# Most declared casks carry Homebrew's `auto_updates` flag and update themselves,
# so they are unaffected either way — ChatGPT.app, which carries the codex CLI,
# is one of those and keeps itself current through Sparkle. The ones that
# depend on this script are the casks with no self-updater — currently
# 1password-cli.

set -euo pipefail

repository="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repository"

# Activation builds the pushed commit from GitHub, so a concurrent update
# cannot activate this run's uncommitted pins; the activation guard at
# darwin-rebuild serializes the activations themselves.

deckFile=modules/home/baredeck.toml
# The BareDeck delivery still owns the checkout it started from.
deliveryReady() {
  local changes remote
  local excludes=(':(exclude)flake.lock' ":(exclude)$deckFile")
  remote=$(git ls-remote --exit-code origin refs/heads/main | cut -f1) || return 1
  changes=$(git status --porcelain --untracked-files=all -- . "${excludes[@]}") || return 1
  [[ "$remote" == "$BAREDECK_BASE" && "$(git rev-parse main)" == "$remote" ]] &&
    [[ -f "$deckFile" && ! -L "$deckFile" ]] &&
    git diff --quiet main HEAD -- . "${excludes[@]}" &&
    git diff --quiet --cached -- . ":(exclude)$deckFile" &&
    { git diff --quiet --cached -- "$deckFile" || git diff --quiet -- "$deckFile"; } &&
    [[ -z "$changes" && "$(git branch --show-current)" == "$BAREDECK_BRANCH" ]]
}

# BareDeck saves through a link into this checkout. Deliver those layout
# edits with the tested pin, without picking up any other pending work.
delivery="${BAREDECK_TESTED_REV:-}"
deliveryBranch="chore/baredeck-$delivery"
flake=.
if [[ -n "$delivery" ]]; then
  [[ "$#" == 1 && "$1" == baredeck && "$delivery" =~ ^[0-9a-f]{40}$ && -n "${BAREDECK_EXPECTED_VERSION:-}" ]]
  BAREDECK_BASE=$(git rev-parse main)
  BAREDECK_BRANCH=$(git branch --show-current)
  export BAREDECK_BASE BAREDECK_BRANCH
  [[ "$BAREDECK_BRANCH" == main || "$BAREDECK_BRANCH" == "$deliveryBranch" ]]
  deliveryReady || { echo "Checkout changed before BareDeck delivery" >&2; exit 1; }
  if [[ "$(git branch --show-current)" == main ]]; then
    git diff --quiet HEAD -- flake.lock
  elif [[ "$(git rev-parse HEAD)" != "$(git rev-parse main)" ]]; then
    # A save after a push can add a layout commit on the next attempt.
    git merge-base --is-ancestor main HEAD
    revisions=$(git rev-list main..HEAD)
    while read -r revision; do
      git verify-commit "$revision"
      git diff --quiet "$revision^" "$revision" -- . ':(exclude)flake.lock' ":(exclude)$deckFile"
    done <<< "$revisions"
    git diff --quiet HEAD -- flake.lock
  fi
fi

dryRun=false
cliProxyUpdate=false
goUpdate=false
inputs=()
# Every direct flake input, from the lock rather than a hand-kept list, so a
# new input is accepted the moment it is locked.
knownInputs="$(jq -r '.nodes.root.inputs | keys[]' flake.lock 2>/dev/null || true)"
for argument in "$@"; do
  case "$argument" in
    --dry-run) dryRun=true ;;
    # ── Application names → what moves ──────────────────────────────────────
    # Claude Code is Anthropic's self-updating native install behind a Nix
    # launcher (modules/home/development.nix); no input or pin carries its
    # version, so there is nothing here to move. Refused rather than ignored:
    # an empty input list would otherwise read as "update everything".
    claude|claude-code)
      echo "error: Claude Code updates itself in the background; nothing in this repository pins it." >&2
      echo "To move it right now, run: claude update" >&2
      exit 1
      ;;
    # agy is Google's self-updating native install behind a Nix launcher
    # (modules/home/ai/default.nix), the same split as Claude Code. The
    # llm-agents build it seeds from never runs once that install exists.
    agy|antigravity|antigravity-cli)
      echo "error: agy updates itself in the background; nothing in this repository pins it." >&2
      echo "To move it right now, run: agy update" >&2
      exit 1
      ;;
    # Herdr is llm-agents' package (modules/home/herdr), served prebuilt
    # from numtide's cache.
    herdr) inputs+=(llm-agents) ;;
    # ChatGPT.app, which bundles the codex CLI, updates itself through Sparkle
    # and nothing declarative can hold or move it (modules/darwin/homebrew.nix,
    # `chatgpt`). What this repository owns is the cask DEFINITION a fresh
    # machine installs from, which lives in the homebrew-cask input; the
    # report section below then says where the installed app stands and that
    # launching it is how it moves.
    codex|chatgpt) inputs+=(homebrew-cask) ;;
    # gcx is a release-tag pin; naming it moves the tag (see the tag section).
    gcx) inputs+=(gcx-src) ;;
    pstack) inputs+=(pstack-src) ;;
    t3-pstack) inputs+=(t3-pstack-src) ;;
    cli-proxy|cliproxyapi|cpa-manager-plus) cliProxyUpdate=true ;;
    go) goUpdate=true ;;
    baredeck) inputs+=(homebrew-divmode-tap) ;;
    -*)
      echo "error: unknown option $argument" >&2
      exit 1
      ;;
    *)
      if ! grep -qx -- "$argument" <<<"$knownInputs"; then
        echo "error: '$argument' is neither an application name nor a flake input." >&2
        echo "applications: baredeck, cli-proxy, codex, gcx, go, herdr, pstack, t3-pstack" >&2
        echo "flake inputs: $(tr '\n' ' ' <<<"$knownInputs")" >&2
        exit 1
      fi
      inputs+=("$argument")
      ;;
  esac
done

# No arguments updates all automatic pins. An explicit list moves what it names.
fullUpdate=false
if (( ${#inputs[@]} == 0 )) && [[ "$cliProxyUpdate" == false && "$goUpdate" == false ]]; then
  fullUpdate=true
fi

host="${HOST:-example-mac}"

# ── Tag-pinned inputs: found here, moved below ──────────────────────────────
# An input whose flake.nix URL names a release tag (gcx-src) is not moved by
# `nix flake update`: the lock can only re-resolve the tag it was given. Until
# 2026-09-17 adoption was a hand edit of flake.nix and this section only
# reported staleness — which in practice meant the pins sat behind while every
# other input advanced (herdr v0.9.0 against v0.9.1, gcx v1.2.0 against
# v1.3.0 on the day this changed). Now a full run, or a run naming the input,
# moves each direct tag pin to upstream's latest release: this section finds
# what is behind, and the step after `nix flake update` rewrites the tag and
# re-locks it. The move is still a reviewable diff — it is printed under "What
# moved" and lands as its own line in the PR — and still gated by the check,
# build and activation below.
#
# The gcx 1.0→1.1 output-shape change (2026-08-16), which silently inverted a
# health check's verdict, is why this prints every move loudly rather than
# folding it into the lock noise. Failures to reach GitHub are printed too: a
# check that cannot run must not read as "everything current".
#
# Transitive tag pins (brew-src, inside nix-homebrew) are reported only; they
# are their owner's to move.
tagMoves=()
wantsInput() {
  local wanted
  [[ "$fullUpdate" == true ]] && return 0
  for wanted in "${inputs[@]}"; do
    [[ "$wanted" == "$1" ]] && return 0
  done
  return 1
}
# True when tag $1 is a strictly newer version than tag $2. `releases/latest`
# never returns a pre-release, so a pin deliberately on one (codex-orchestrator
# v0.5.1) compares ahead of "latest"; #116 moved it back to v0.5.0 that way.
versionNewer() {
  local a="${1#v}" b="${2#v}"
  [[ "$a" != "$b" ]] && [[ "$(printf '%s\n%s\n' "$a" "$b" | sort -V | tail -n 1)" == "$a" ]]
}
echo "==> Tag-pinned inputs"
if ! command -v jq >/dev/null 2>&1; then
  echo "    warning: jq not found — cannot check tag-pin staleness" >&2
else
  while IFS=$'\t' read -r name owner repo ref via; do
    release_json=""
    if command -v gh >/dev/null 2>&1; then
      release_json="$(gh api "repos/${owner}/${repo}/releases/latest" 2>/dev/null || true)"
    fi
    if [[ -z "$release_json" ]]; then
      release_json="$(curl -fsSL --max-time 10 \
        "https://api.github.com/repos/${owner}/${repo}/releases/latest" 2>/dev/null || true)"
    fi
    latest="$(jq -r '.tag_name // empty' <<<"$release_json" 2>/dev/null || true)"
    if [[ -z "$latest" ]]; then
      echo "    ${name}: pinned ${ref} — could not determine latest release of ${owner}/${repo} (offline, rate-limited, or no releases)" >&2
    elif [[ "$latest" == "$ref" ]]; then
      echo "    ${name}: ${ref} (current)"
    elif [[ "$via" == "direct" && ! "$latest" =~ ^v?[0-9]+(\.[0-9]+)+$ ]]; then
      echo "    ${name}: pinned ${ref}; upstream's latest release is tagged '${latest}', not a plain version — not moving to it" >&2
    elif [[ "$via" == "direct" ]] && ! versionNewer "$latest" "$ref"; then
      echo "    ${name}: pinned ${ref} is ahead of upstream's latest release ${latest} — not moving it backwards"
    elif [[ "$via" == "direct" ]] && wantsInput "$name"; then
      echo "    ${name}: pinned ${ref}, upstream has ${latest} — moving"
      tagMoves+=("${name}"$'\t'"${owner}"$'\t'"${repo}"$'\t'"${ref}"$'\t'"${latest}")
    elif [[ "$via" == "direct" ]]; then
      echo "    ${name}: pinned ${ref}, upstream has ${latest} — not named in this run; './scripts/update.sh ${name}' moves it"
    else
      # A transitive pin is not ours to edit: it moves when ITS owner bumps
      # the tag and this lock re-locks that input. brew-src (nix-homebrew's
      # tested pin of the brew program) is the expected case here.
      echo "    ${name}: pinned ${ref} by the ${via} input, upstream has ${latest} — adopts automatically via './scripts/update.sh ${via}' once ${via} bumps it"
    fi
  done < <(jq -r '
    .nodes as $nodes
    | ($nodes.root.inputs | [to_entries[].value]) as $rootKeys
    | $nodes | to_entries[]
    # alchemy-src is excluded: its tag must equal the Alchemy release the
    # projects install (flake.nix), never the latest upstream release.
    | select(.key != "root"
             and .key != "alchemy-src"
             and .value.original.type == "github"
             and ((.value.original.ref // "") | test("^v?[0-9]")))
    | .key as $k
    | (if ($rootKeys | index($k)) then "direct" else
         ([$nodes | to_entries[]
           | select(.key != "root"
                    and ((.value.inputs // {}) | [to_entries[].value] | flatten | index($k)))
           | .key] | first // "unknown")
       end) as $via
    | [$k, .value.original.owner, .value.original.repo, .value.original.ref, $via]
    | @tsv' flake.lock)
fi

# pmwoz's T3 port pins one cursor/plugins revision in its pins.json, and the
# contract in ai/pstack requires pstack-src to be exactly that revision. So
# the port moves only together with pstack, and pstack moves only to the
# revision the port pins: `nixup t3-pstack pstack` moves both.
t3Pin=""
if [[ "$fullUpdate" == false ]] && { wantsInput t3-pstack-src || wantsInput pstack-src; }; then
  t3Ref="$(jq -er '.nodes["t3-pstack-src"].locked.rev' flake.lock)"
  t3Latest="$t3Ref"
  if wantsInput t3-pstack-src; then
    t3Latest="$(gh api repos/pmwoz/t3-pstack/commits/HEAD --jq .sha)"
  fi
  t3Pin="$(gh api -H 'Accept: application/vnd.github.raw' \
    "repos/pmwoz/t3-pstack/contents/pins.json?ref=$t3Latest" | jq -er '.upstream.commit')"
  [[ "$t3Pin" =~ ^[0-9a-f]{40}$ ]] || { echo "error: no cursor revision in t3-pstack's pins.json" >&2; exit 1; }
  pstackRef="$(jq -er '.nodes["pstack-src"].locked.rev' flake.lock)"
  if [[ "$t3Pin" != "$pstackRef" ]] && ! wantsInput pstack-src; then
    echo "error: t3-pstack ${t3Latest:0:8} pins cursor/plugins $t3Pin, but pstack-src is $pstackRef." >&2
    echo "Move both together: nixup t3-pstack pstack" >&2
    exit 1
  fi
  if [[ "$t3Ref" != "$t3Latest" ]]; then
    echo "==> Review t3-pstack: $t3Ref -> $t3Latest (pins cursor/plugins $t3Pin)"
    gh api "repos/pmwoz/t3-pstack/compare/$t3Ref...$t3Latest" \
      --jq '.commits[] | [.sha[0:8], (.commit.message | split("\n")[0])] | join(" ")'
    tagMoves+=($'t3-pstack-src\tpmwoz\tt3-pstack\t'"$t3Ref"$'\t'"$t3Latest")
  fi
fi

# Use the same clean-file guard and URL rewrite as release tags. The contract
# check fails after a move and prints the refresh command for use after review.
if [[ "$fullUpdate" == false ]] && wantsInput pstack-src; then
  ref="$(jq -er '.nodes["pstack-src"].locked.rev' flake.lock)"
  since="$(gh api "repos/cursor/plugins/commits/$ref" --jq '.commit.committer.date')"
  # Every commit since the pin that touched pstack's source or the generated
  # Claude Code tree this repository installs, newest first. --paginate is
  # bounded by --since, so the list is complete, never truncated at one page.
  pstackChanges="$(
    for path in pstack harness/pstack/claude-code; do
      gh api --paginate "repos/cursor/plugins/commits?path=$path&since=$since&per_page=100" \
        --jq '.[] | [.commit.committer.date, .sha, (.commit.message | split("\n")[0])] | @tsv' ||
        exit 1 # both histories or none: a partial list could hide a change
    done | sort -ru
  )"
  # The T3 port's pin, not upstream's newest commit (see t3-pstack above).
  latest="$t3Pin"
  [[ "$latest" =~ ^[0-9a-f]{40}$ ]] || { echo "error: no pstack revision" >&2; exit 1; }
  newest="$(head -n 1 <<<"$pstackChanges" | cut -f 2)"
  if [[ "$newest" != "$latest" ]]; then
    echo "==> pstack: upstream has ${newest:0:8}; t3-pstack pins ${latest:0:8}, so pstack-src stops there"
  fi
  if [[ "$ref" != "$latest" ]]; then
    echo "==> Review pstack: $ref -> $latest"
    cutoff="$(gh api "repos/cursor/plugins/commits/$latest" --jq '.commit.committer.date')"
    awk -F '\t' -v ref="$ref" -v cutoff="$cutoff" '$2 == ref { exit } $1 <= cutoff { print substr($2, 1, 8), $3 }' <<<"$pstackChanges"
    tagMoves+=($'pstack-src\tcursor\tplugins\t'"$ref"$'\t'"$latest")
  fi
fi

# ── ChatGPT / Codex: where it is, reported, not moved ───────────────────────
# ChatGPT.app carries the codex CLI and is a plain auto_updates cask: Homebrew
# installs it once and Sparkle keeps it current from OpenAI's own appcast. It
# was held in an in-repo pinned tap from 2026-09-01 to 2026-09-05, with a
# Sparkle kill switch in user defaults, until measurement showed the app
# rewrites both SU* keys to true within ten seconds of every launch — no
# declarative hold exists, so the pin was removed rather than kept as
# decoration. What this script CAN do is say where things stand: the app's
# own version, what the lock's cask definition would install on a fresh
# machine, and what OpenAI has published. If the app is behind, launching it
# is the update; if the lock is behind, `./scripts/update.sh homebrew-cask`.
echo "==> ChatGPT / Codex (updates itself through Sparkle; reported, not moved here)"
chatgptApp="/Applications/ChatGPT.app"
if [[ -d "$chatgptApp" ]]; then
  appVersion="$(/usr/bin/defaults read "$chatgptApp/Contents/Info.plist" CFBundleShortVersionString 2>/dev/null || echo unknown)"
  codexVersion="$("$chatgptApp/Contents/Resources/codex-cli/bin/codex" --version 2>/dev/null || echo unknown)"
  lockRev="$(jq -r '.nodes["homebrew-cask"].locked.rev // empty' flake.lock 2>/dev/null || true)"
  lockVersion="$(curl -fsSL --max-time 10 \
    "https://raw.githubusercontent.com/Homebrew/homebrew-cask/${lockRev:-HEAD}/Casks/c/chatgpt.rb" 2>/dev/null \
    | sed -n 's/^ *version "\([^"]*\)".*/\1/p' | head -n 1 || true)"
  appcastVersion="$(curl -fsSL --max-time 10 \
    "https://persistent.oaistatic.com/codex-app-prod/appcast.xml" 2>/dev/null \
    | sed -n 's/.*<sparkle:shortVersionString>\([^<]*\)<.*/\1/p' | head -n 1 || true)"
  echo "    installed app ${appVersion} (${codexVersion}); lock's cask ${lockVersion:-unknown}; OpenAI's appcast ${appcastVersion:-unknown}"
  if [[ -n "$appcastVersion" && "$appVersion" != "$appcastVersion" ]]; then
    echo "    app is behind OpenAI — launch ChatGPT (or Check for Updates in it) to move it"
  fi
else
  echo "    ChatGPT.app not installed"
fi
echo

# One line per moved input, old -> new, comparing the given old lock against
# the current flake.lock. Rolling branch inputs (nixpkgs, homebrew-cask, …)
# have no version string, so the commit DATE is printed beside each rev — for
# those inputs the date is the version a human can reason about. A new input
# shows "-" on the old side. Requires jq; callers fall back to a diff stat.
describeLockMoves() {
  jq -r --slurpfile old "$1" '
    def short($r): $r // "" | if length >= 7 then .[0:7] else "-" end;
    def day($t): $t // 0 | todate | .[0:10];
    $old[0].nodes as $o
    | .nodes as $n
    | [ $n | keys[] | select(. != "root") ]
    | map(select(($n[.].locked.rev // $n[.].locked.narHash // "")
                 != (($o[.] // { }).locked.rev // ($o[.] // { }).locked.narHash // "")))
    | .[]
    | "    \(.): \(short(($o[.] // { }).locked.rev)) (\(day(($o[.] // { }).locked.lastModified))) -> \(short($n[.].locked.rev)) (\(day($n[.].locked.lastModified)))"
  ' flake.lock
}

# Keep the pre-update state so the summary below reports what actually changed
# rather than what was requested. Every file this script may move is listed in
# versionFiles: the lock, and the pin this repository keeps itself.
gcxPin="modules/home/gcx-pin.json"
goPin="modules/home/go-pin.json"
versionFiles=(flake.lock "$gcxPin" "$goPin")
if [[ -n "$delivery" ]]; then versionFiles=(flake.lock "$deckFile"); fi
cliProxyPin="modules/home/cli-proxy-pin.json"
if [[ "$fullUpdate" == true || "$cliProxyUpdate" == true ]]; then
  if ! git diff --quiet HEAD -- "$cliProxyPin"; then
    echo "error: CLIProxyAPI pins have uncommitted changes; not updating over them." >&2
    exit 1
  fi
  versionFiles+=("$cliProxyPin")
fi
for file in "${versionFiles[@]}"; do
  if [[ -n "$delivery" ]]; then continue; fi
  if ! git diff --quiet HEAD -- "$file"; then
    echo "error: $file has uncommitted changes; not updating or committing over them." >&2
    exit 1
  fi
done

# Moving a tag rewrites flake.nix, so on a run that moves one flake.nix is a
# file this script owns and lands. It is added ONLY on those runs, and only
# when flake.nix is clean: the landing step commits every file in
# versionFiles, and an unrelated edit sitting in flake.nix must never be swept
# into an automated version bump.
if (( ${#tagMoves[@]} > 0 )); then
  if ! git diff --quiet HEAD -- flake.nix; then
    echo "error: flake.nix has uncommitted changes; not moving pins over them." >&2
    echo "Commit or stash them, then run again." >&2
    exit 1
  fi
  versionFiles+=(flake.nix)
fi
before="$(mktemp -d)"
trap 'rm -rf "$before"' EXIT
for file in "${versionFiles[@]}"; do
  mkdir -p "$before/$(dirname "$file")"
  cp "$file" "$before/$file"
done

if [[ -n "$delivery" ]]; then
  # Resolve separately: a newer, untested tap must never hit flake.lock.
  git show "$BAREDECK_BASE:flake.lock" > "$before/base.lock"
  nix flake update "${inputs[@]}" --refresh --output-lock-file "$before/tested.lock"
  jq -e --arg rev "$delivery" --slurpfile old "$before/base.lock" '
    .nodes["homebrew-divmode-tap"].locked.rev == $rev and
    (del(.nodes["homebrew-divmode-tap"].locked) == ($old[0] | del(.nodes["homebrew-divmode-tap"].locked)))
  ' "$before/tested.lock" >/dev/null
  if ! deliveryReady || ! cmp -s "$before/flake.lock" flake.lock || ! cmp -s "$before/$deckFile" "$deckFile"; then
    echo "Checkout changed during tap resolution"; exit 1
  fi
  # The branch records ownership before the first write. On retry accept
  # only the untouched base or the exact lock resolved for this revision.
  cmp -s "$before/tested.lock" flake.lock || cmp -s "$before/base.lock" flake.lock
  if [[ "$BAREDECK_BRANCH" == main ]] &&
    { ! cmp -s "$before/tested.lock" flake.lock || ! git diff --quiet HEAD -- "$deckFile"; }; then
    git switch -c "$deliveryBranch"
    BAREDECK_BRANCH="$deliveryBranch"
  fi
  if ! cmp -s "$before/tested.lock" flake.lock; then
    cp "$before/tested.lock" flake.lock
  fi
  # Freeze just the verified lock and the saved layout on top of main.
  lockBlob=$(git hash-object -w "$before/tested.lock")
  deckBlob=$(git hash-object -w "$before/$deckFile")
  GIT_INDEX_FILE="$before/index" git read-tree "$BAREDECK_BASE"
  GIT_INDEX_FILE="$before/index" git update-index --cacheinfo "100644,$lockBlob,flake.lock"
  GIT_INDEX_FILE="$before/index" git update-index --cacheinfo "100644,$deckBlob,$deckFile"
  BAREDECK_TREE=$(GIT_INDEX_FILE="$before/index" git write-tree)
  mkdir "$before/source"
  git archive "$BAREDECK_TREE" | tar -xf - -C "$before/source"
  BAREDECK_SOURCE=$(nix store add "$before/source")
  export BAREDECK_SOURCE
  flake="path:$BAREDECK_SOURCE"
elif [[ "$fullUpdate" == true ]]; then
  echo "==> Updating every input"
  nix flake update
elif (( ${#inputs[@]} > 0 )); then
  echo "==> Updating: ${inputs[*]}"
  nix flake update "${inputs[@]}"
fi

# ── Go: go.dev's newest release, before anything that builds with it ───────
# modules/home/go.nix builds this repository's Go programs with the release in
# go-pin.json, through nixpkgs' derivation for that minor line, because nixpkgs
# trails Go patch releases and upstreams raise their go.mod requirement on
# release day (2026-10-21: gcx v1.7.1 needed go 1.26.10; nixos-26.05 had
# 1.26.8). It moves after the lock, so the minor-line derivations it can use
# are the updated nixpkgs' ones, and before the tags, which are checked
# against it.
goMoveLines=()
if [[ "$fullUpdate" == true || "$goUpdate" == true ]]; then
  goLines="$(nix eval --impure --json --expr '
    builtins.filter (name: builtins.match "go_[0-9]+_[0-9]+" name != null)
      (builtins.attrNames (builtins.getFlake "git+file://'"$repository"'").inputs.nixpkgs.legacyPackages.${builtins.currentSystem})')"
  goRelease="$(curl -fsSL --max-time 30 'https://go.dev/dl/?mode=json' | jq -ec --argjson lines "$goLines" '
    [.[] | select(.stable)
     | select((.version | ltrimstr("go") | split(".")[0:2] | "go_" + join("_")) as $line
              | $lines | index($line))]
    | first
    | { version: (.version | ltrimstr("go")),
        sha256: (.files[] | select(.kind == "source") | .sha256) }')"
  goVersion="$(jq -r '.version' <<<"$goRelease")"
  oldGoVersion="$(jq -er '.version' "$goPin")"
  if [[ "$goVersion" != "$oldGoVersion" ]]; then
    goHash="$(nix hash convert --hash-algo sha256 --to sri "$(jq -r '.sha256' <<<"$goRelease")")"
    jq -n --arg version "$goVersion" --arg hash "$goHash" '{ version: $version, hash: $hash }' > "$goPin"
    goMoveLines+=("    go: ${oldGoVersion} -> ${goVersion}")
    echo "==> Go: ${oldGoVersion} -> ${goVersion}"
  else
    echo "==> Go: ${goVersion} (current)"
  fi
fi
goVersion="$(jq -er '.version' "$goPin")"

# ── Tag-pinned inputs: rewrite the tag, re-lock ─────────────────────────────
# The URL in flake.nix is the single place a tag is written; versions derived
# from it (gcx's, in modules/home/development.nix) are read back from the lock.
# The sed is anchored on the exact `github:owner/repo/oldtag"` string found in
# the lock, and verified to have changed the file, so a URL written any other
# way fails loudly instead of re-locking the old tag and calling it moved.
# A release whose go.mod needs a newer Go than go-pin.json holds stays where
# it is, said loudly, rather than failing the whole build: go.dev had no such
# Go yet, or nixpkgs has no derivation for its minor line.
tagMoveLines=()
heldLines=()
for move in "${tagMoves[@]}"; do
  IFS=$'\t' read -r name owner repo ref latest <<<"$move"
  requiredGo=""
  if [[ "$name" != pstack-src && "$name" != t3-pstack-src ]]; then
    requiredGo="$(curl -fsSL --max-time 30 \
      "https://raw.githubusercontent.com/${owner}/${repo}/${latest}/go.mod" 2>/dev/null \
      | sed -n 's/^go \([0-9][0-9.]*\).*/\1/p' || true)"
  fi
  if [[ -n "$requiredGo" ]] && versionNewer "$requiredGo" "$goVersion"; then
    heldLines+=("    ${name}: held at ${ref}; ${latest} needs go ${requiredGo}, newest buildable is ${goVersion}")
    continue
  fi
  sed -i '' -e "s|github:${owner}/${repo}/${ref}\"|github:${owner}/${repo}/${latest}\"|" flake.nix
  if ! grep -q "github:${owner}/${repo}/${latest}\"" flake.nix; then
    echo "error: could not find 'github:${owner}/${repo}/${ref}' in flake.nix to move ${name} to ${latest}" >&2
    exit 1
  fi
  nix flake update "$name"
  tagMoveLines+=("    ${name}: ${ref} -> ${latest}")
done

sourceMoveLines=()
if [[ "$fullUpdate" == true || "$cliProxyUpdate" == true ]]; then
  echo "==> Updating CLIProxyAPI and CPA Manager Plus source pins"
  for component in gateway manager; do
    repo=$(jq -er --arg component "$component" '.[$component].repository' "$cliProxyPin")
    release=$(curl -fsSL --max-time 30 "https://api.github.com/repos/$repo/releases/latest")
    tag=$(jq -er '.tag_name' <<<"$release")
    if [[ ! "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
      echo "error: $repo latest release is not a stable version: $tag" >&2
      exit 1
    fi
    version=${tag#v}
    oldVersion=$(jq -er --arg component "$component" '.[$component].version' "$cliProxyPin")
    if [[ "$oldVersion" == "$version" ]]; then
      continue
    fi
    sourceHash=$(nix store prefetch-file --json \
      "https://codeload.github.com/$repo/tar.gz/refs/tags/$tag" | jq -er '.hash')
    jq --arg component "$component" --arg version "$version" --arg hash "$sourceHash" \
      '.[$component].version = $version | .[$component].sourceHash = $hash' \
      "$cliProxyPin" > "$before/source-pin.json"
    cat "$before/source-pin.json" > "$cliProxyPin"
    if [[ "$oldVersion" != "$version" ]]; then
      sourceMoveLines+=("    ${repo}: ${oldVersion} -> ${version}")
    fi
  done
fi

unchanged=true
for file in "${versionFiles[@]}"; do
  /usr/bin/cmp -s "$before/$file" "$file" || unchanged=false
done
if [[ "$unchanged" == true && -z "$delivery" ]]; then
  echo "==> Already current; nothing moved"
  exit 0
fi

echo
echo "==> What moved"
if command -v jq >/dev/null 2>&1; then
  describeLockMoves "$before/flake.lock"
  (( ${#goMoveLines[@]} > 0 )) && printf '%s\n' "${goMoveLines[@]}"
  (( ${#tagMoveLines[@]} > 0 )) && printf '%s\n' "${tagMoveLines[@]}"
  (( ${#sourceMoveLines[@]} > 0 )) && printf '%s\n' "${sourceMoveLines[@]}"
else
  git --no-pager diff --stat -- "${versionFiles[@]}" || true
fi
if (( ${#heldLines[@]} > 0 )); then
  echo "==> Held back" >&2
  printf '%s\n' "${heldLines[@]}" >&2
fi

# Check and build before publishing a bump. A build failure leaves the
# changes in the working tree for inspection.
echo
echo "==> Checking"
nix flake check "$flake"

# Source release updates may change fixed-output dependency hashes. Refresh
# only known dependency derivations for pins moved by this run, using Nix's
# verified go.sum/package-lock downloads. Four bounded attempts cover the
# panel dependency, Manager's dependent Go fetch, and a final checked build.
# Patch failures and all other build errors remain fatal.
buildSystem() {
  nix build --no-link --keep-going "$flake#darwinConfigurations.${host}.system" 2>&1 | tee "$before/build.log"
  return "${PIPESTATUS[0]}"
}

echo "==> Building $host"
for attempt in 1 2 3 4; do
  if buildSystem; then
    break
  fi
  movedHash=false
  gcxVendorHash=""
  if printf '%s\n' "${tagMoveLines[@]}" | grep -q '^    gcx-src:'; then
    gcxVendorHash="$(/usr/bin/awk '
      /hash mismatch in fixed-output derivation .*-gcx-[^ ]*-go-modules\.drv/ { found = 1 }
      found && $1 == "got:" { print $2; exit }' "$before/build.log")"
  fi
  if [[ "$gcxVendorHash" =~ ^sha256-[A-Za-z0-9+/]{43}=$ ]]; then
    jq -n --arg vendorHash "$gcxVendorHash" '{ vendorHash: $vendorHash }' > "$gcxPin"
    movedHash=true
  fi
  if (( ${#sourceMoveLines[@]} > 0 )); then
    for spec in 'gateway:vendorHash:cli-proxy-api-local:go-modules' \
                'manager:vendorHash:cpa-manager-plus-local:go-modules' \
                'manager:npmDepsHash:cpa-manager-plus-local-panel:npm-deps' \
                'manager:lockHash:cpa-manager-plus-local:npm-lock'; do
      IFS=: read -r component field package suffix <<<"$spec"
      version=$(jq -er --arg component "$component" '.[$component].version' "$cliProxyPin")
      dependencyHash=$(/usr/bin/awk -v pattern="-${package}-${version}-${suffix}.drv" '
        /hash mismatch in fixed-output derivation/ { found = index($0, pattern) > 0 }
        found && $1 == "got:" { print $2; exit }' "$before/build.log")
      if [[ "$dependencyHash" =~ ^sha256-[A-Za-z0-9+/]{43}=$ ]]; then
        jq --arg component "$component" --arg field "$field" --arg hash "$dependencyHash" \
          '.[$component][$field] = $hash' "$cliProxyPin" > "$before/dependency-pin.json"
        cat "$before/dependency-pin.json" > "$cliProxyPin"
        movedHash=true
      fi
    done
  fi
  if [[ "$movedHash" != true || "$attempt" == 4 ]]; then
    exit 1
  fi
  echo "==> Pinned dependency hashes refreshed; checking the build again"
done

if [[ "$dryRun" == true ]]; then
  echo
  echo "==> Built successfully; not activating (--dry-run)"
  echo "    Review the diff of ${versionFiles[*]}, commit and push to a branch, then activate it:"
  echo "    sudo darwin-rebuild switch --flake github:DivMode/nix-config/<commit>#$host"
  exit 0
fi

activate() {
  echo
  echo "==> Activating $1"
  local flake="github:DivMode/nix-config/$1"
  if [[ -n "$delivery" ]]; then
    # The pushed commit must be the tree that was tested.
    [[ "$(nix flake prefetch --json "$flake" | jq -er .storePath)" == "$BAREDECK_SOURCE" ]] || {
      echo "Pushed commit differs from the tested BareDeck source" >&2
      exit 1
    }
    deliveryReady || { echo "Checkout changed before activation" >&2; exit 1; }
  fi
  # The activation guard checks this commit against the live system.
  sudo darwin-rebuild switch --flake "$flake#$host"
  if [[ -n "$delivery" ]]; then
    installed=$(/Applications/BareDeck.app/Contents/MacOS/baredeck --version)
    [[ "$installed" == "$BAREDECK_EXPECTED_VERSION" ]] || {
      echo "Expected $BAREDECK_EXPECTED_VERSION, found $installed" >&2
      exit 1
    }
    deliveryReady || { echo "Checkout changed during activation"; exit 1; }
    git diff --quiet "$BAREDECK_TREE" -- "${versionFiles[@]}" || { echo "Lock or layout changed during activation"; exit 1; }
  fi
}

base=HEAD
if [[ -n "$delivery" ]]; then
  if ! deliveryReady || ! git diff --quiet "$BAREDECK_TREE" -- "${versionFiles[@]}"; then
    echo "Checkout changed during build"; exit 1
  fi
  base=main
fi
if git diff --quiet "$base" -- "${versionFiles[@]}"; then
  # The tested tap can already be on main while the app still needs installing.
  activate "$(git rev-parse "$base")"
  echo "    ${versionFiles[*]} already match $base; nothing to land"
  exit 0
fi

# Publish only this run's files. Any other changes would block activation.
echo
echo "==> Publishing the version bump on a branch"
excludes=()
for file in "${versionFiles[@]}"; do
  excludes+=(":(exclude)$file")
done
changes=$(git status --porcelain --untracked-files=all -- . "${excludes[@]}")
if [[ -n "$changes" ]]; then
  echo "error: uncommitted changes besides ${versionFiles[*]}. Commit or stash them before publishing and activating." >&2
  exit 1
fi

startBranch="$(git branch --show-current)"
if [[ -z "$startBranch" ]]; then
  echo "error: detached HEAD. Commit and push the bump to a branch before activating." >&2
  exit 1
fi

# What moved, old -> new per line, for the commit message and PR body — the
# same listing the terminal summary printed, but computed against HEAD rather
# than the in-run snapshot so the recorded diff is exactly what this commit
# lands. Best-effort: jq's absence already only costs the staleness report
# above, and it only costs the detailed listing here.
moved="flake inputs and pins (jq unavailable for the detailed listing)"
if command -v jq >/dev/null 2>&1; then
  headLock="$(mktemp)"
  git show "$base:flake.lock" > "$headLock"
  moved="$(
    (( ${#goMoveLines[@]} > 0 )) && printf '%s\n' "${goMoveLines[@]}"
    (( ${#tagMoveLines[@]} > 0 )) && printf '%s\n' "${tagMoveLines[@]}"
    (( ${#sourceMoveLines[@]} > 0 )) && printf '%s\n' "${sourceMoveLines[@]}"
    (( ${#heldLines[@]} > 0 )) && printf '%s\n' "${heldLines[@]}"
    describeLockMoves "$headLock" || echo "    (listing failed)"
  )"
  rm -f "$headLock"
fi

# The commit title names the lock only when the lock moved; a run that moved
# only a pin file must not be recorded as a flake input update.
title="chore(flake): update inputs"
if git diff --quiet "$base" -- flake.lock; then
  title="chore(pins): update pinned versions"
fi
if [[ -n "$delivery" ]] && ! git diff --quiet "$base" -- "$deckFile"; then
  title="chore(baredeck): deliver $BAREDECK_EXPECTED_VERSION with saved layout"
  moved="${moved}
    $deckFile: saved layout"
fi

if [[ -n "$delivery" ]]; then
  branch="$deliveryBranch"
  [[ "$startBranch" == "$branch" ]]
  startBranch=main
else
  branch="chore/flake-lock-$(date +%Y%m%d-%H%M%S)"
  git switch -c "$branch"
fi
if ! git diff --quiet HEAD -- "${versionFiles[@]}"; then
  git commit -m "$title" -m "Moved:
${moved}

Prepared by scripts/update.sh after nix flake check and a full system build." -- "${versionFiles[@]}"
fi
commit=$(git rev-parse "refs/heads/$branch")
if [[ -n "$delivery" ]]; then
  [[ "$(git rev-parse "$commit^{tree}")" == "$BAREDECK_TREE" ]] || {
    echo "Refusing to push a different tree from the tested one" >&2
    exit 1
  }
  git push origin "$commit:refs/heads/$branch"
else
  git push -u origin "$branch"
fi
activate "$commit"

echo
echo "==> Landing the activated version bump on main"
pr=""
if [[ -n "$delivery" ]]; then
  pr=$(gh pr list --base main --head "$branch" --json number,headRefOid \
    --jq ".[] | select(.headRefOid == \"$commit\") | .number")
fi
if [[ -z "$pr" ]]; then
  gh pr create \
    --base main --head "$branch" \
    --title "$title" \
    --body "Moved:

${moved}

\`scripts/update.sh\` checked and built the update, pushed this commit, then activated it."
fi
# --delete-branch also checks the default branch out afterwards and pulls it,
# so a run started from main ends on an up-to-date main with a clean tree.
gh pr merge "${pr:-$branch}" --squash --delete-branch --match-head-commit "$commit"

if [[ -z "$delivery" && "$startBranch" != "$(git branch --show-current)" ]] \
  && git show-ref --quiet "refs/heads/$startBranch"; then
  git switch "$startBranch"
fi

echo
echo "==> Landed: $(git log --oneline -1 origin/main 2>/dev/null || true)"
