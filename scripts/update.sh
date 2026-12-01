#!/usr/bin/env bash
#
# Move the pinned inputs forward, then build and activate the result.
#
# Versions in this repository are pinned in flake.lock, so nothing on the Mac
# advances on its own. That is deliberate — activation is reproducible, and a
# version change arrives as a reviewable diff — but it means updating is an
# explicit act. This is that act, as one command.
#
# You never edit a version by hand. `nix flake update` rewrites the lock; this
# script prints exactly what moved, builds it, activates, and then lands the
# lock bump on main (branch, PR, squash-merge) so the machine and the
# repository do not drift apart.
#
# Typed as `nixup` — modules/home/default.nix aliases it, and arguments pass
# through — so nobody types this path:
#
#   nixup                    # every input and every pin
#   nixup codex              # ChatGPT/Codex: the cask definition, plus where the app stands
#   nixup gcx                # gcx: the release tag in flake.nix and the Go vendor hash
#   nixup go                 # Go toolchain for source-built Go programs (go-pin.json)
#   nixup cli-proxy          # upstream gateway and Manager Full source releases
#   nixup herdr              # Herdr: the llm-agents input that packages it
#   nixup opendeck           # OpenDeck's prebuilt macOS release
#   nixup agentdeck          # AgentDeck's daemon source and Stream Deck plugin releases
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
# OpenDeck has no Homebrew cask (#323). It ships a prebuilt app as a release
# asset, so opendeck-pin.json pins the archive directly for pkgs.fetchurl.
# "Every input" means every input: nothing declared here waits for a hand edit.
#
# Most declared casks carry Homebrew's `auto_updates` flag and update themselves,
# so they are unaffected either way — ChatGPT.app, which carries the codex CLI,
# is one of those and keeps itself current through Sparkle. The ones that
# depend on this script are the casks with no self-updater — currently
# 1password-cli.

set -euo pipefail

repository="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repository"

if [[ ! -f local.nix ]]; then
  echo "error: $repository/local.nix is missing; see docs/setup/new-mac.md" >&2
  exit 1
fi

export NIX_CONFIG_LOCAL="$repository/local.nix"

dryRun=false
cliProxyUpdate=false
goUpdate=false
opendeckUpdate=false
agentdeckUpdate=false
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
    # Herdr is llm-agents' package too (modules/home/herdr), served prebuilt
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
    cli-proxy|cliproxyapi|cpa-manager-plus) cliProxyUpdate=true ;;
    go) goUpdate=true ;;
    opendeck) opendeckUpdate=true ;;
    agentdeck) agentdeckUpdate=true ;;
    -*)
      echo "error: unknown option $argument" >&2
      exit 1
      ;;
    *)
      if ! grep -qx -- "$argument" <<<"$knownInputs"; then
        echo "error: '$argument' is neither an application name nor a flake input." >&2
        echo "applications: agentdeck, cli-proxy, codex, gcx, go, herdr, opendeck" >&2
        echo "flake inputs: $(tr '\n' ' ' <<<"$knownInputs")" >&2
        exit 1
      fi
      inputs+=("$argument")
      ;;
  esac
done

# No arguments at all means everything: every lock input AND every pin. An
# explicit list moves exactly what it names.
fullUpdate=false
if (( ${#inputs[@]} == 0 )) && [[ "$cliProxyUpdate" == false && "$goUpdate" == false && "$opendeckUpdate" == false && "$agentdeckUpdate" == false ]]; then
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
cliProxyPin="modules/home/cli-proxy-pin.json"
if [[ "$fullUpdate" == true || "$cliProxyUpdate" == true ]]; then
  if ! git diff --quiet HEAD -- "$cliProxyPin"; then
    echo "error: CLIProxyAPI pins have uncommitted changes; not updating over them." >&2
    exit 1
  fi
  versionFiles+=("$cliProxyPin")
fi
opendeckPin="modules/home/opendeck-pin.json"
if [[ "$fullUpdate" == true || "$opendeckUpdate" == true ]]; then
  versionFiles+=("$opendeckPin")
fi
agentdeckPin="modules/home/agentdeck-pin.json"
if [[ "$fullUpdate" == true || "$agentdeckUpdate" == true ]]; then
  versionFiles+=("$agentdeckPin")
fi
for file in "${versionFiles[@]}"; do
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
    echo "error: flake.nix has uncommitted changes; not moving release tags over them." >&2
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

if [[ "$fullUpdate" == true ]]; then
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
  requiredGo="$(curl -fsSL --max-time 30 \
    "https://raw.githubusercontent.com/${owner}/${repo}/${latest}/go.mod" 2>/dev/null \
    | sed -n 's/^go \([0-9][0-9.]*\).*/\1/p' || true)"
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

opendeckMoveLines=()
if [[ "$fullUpdate" == true || "$opendeckUpdate" == true ]]; then
  opendeckRepo="nekename/OpenDeck"
  opendeckAsset="OpenDeck_aarch64.app.tar.gz"
  release_json=""
  if command -v gh >/dev/null 2>&1; then
    # gh can print an error body before failing; only a success counts.
    release_json="$(gh api "repos/$opendeckRepo/releases/latest" 2>/dev/null)" || release_json=""
  fi
  if [[ -z "$release_json" ]]; then
    release_json="$(curl -fsSL --max-time 10 "https://api.github.com/repos/$opendeckRepo/releases/latest")"
  fi
  tag="$(jq -r '.tag_name // empty' <<<"$release_json")"
  if [[ ! "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "error: $opendeckRepo latest release is not a stable version: $tag" >&2
    exit 1
  fi
  if ! jq -e --arg asset "$opendeckAsset" 'any(.assets[]; .name == $asset)' <<<"$release_json" >/dev/null; then
    echo "error: $opendeckRepo release $tag does not provide $opendeckAsset" >&2
    exit 1
  fi
  opendeckVersion="${tag#v}"
  oldOpendeckVersion="$(jq -er '.version' "$opendeckPin")"
  if [[ "$opendeckVersion" != "$oldOpendeckVersion" ]] && ! versionNewer "$opendeckVersion" "$oldOpendeckVersion"; then
    echo "==> OpenDeck: pinned ${oldOpendeckVersion} is ahead of upstream's latest release ${opendeckVersion} — not moving it backwards"
  elif [[ "$opendeckVersion" != "$oldOpendeckVersion" ]]; then
    opendeckHash="$(nix store prefetch-file --json \
      "https://github.com/$opendeckRepo/releases/download/$tag/$opendeckAsset" | jq -er '.hash')"
    jq -n --arg version "$opendeckVersion" --arg hash "$opendeckHash" \
      '{ version: $version, hash: $hash }' > "$before/opendeck-pin.json"
    cat "$before/opendeck-pin.json" > "$opendeckPin"
    opendeckMoveLines+=("    opendeck: ${oldOpendeckVersion} -> ${opendeckVersion}")
  else
    echo "==> OpenDeck: ${opendeckVersion} (current)"
  fi
fi

agentdeckMoveLines=()
agentdeckDaemonVersion=""
if [[ "$fullUpdate" == true || "$agentdeckUpdate" == true ]]; then
  agentdeckRepo="puritysb/AgentDeck"
  releases="repos/$agentdeckRepo/releases?per_page=100"
  releasePages="$before/agentdeck-releases.json"
  if ! command -v gh >/dev/null 2>&1 || ! gh api --paginate "$releases" > "$releasePages" 2>/dev/null; then
    # Discard partial output (or an error body) from gh before falling back.
    : > "$releasePages"
    page=1
    while :; do
      release_json="$(curl -fsSL --max-time 10 "https://api.github.com/$releases&page=$page")"
      printf '%s\n' "$release_json" >> "$releasePages"
      count="$(jq -er 'if type == "array" then length else error("expected release list") end' <<<"$release_json")"
      if (( count < 100 )); then
        break
      fi
      page=$((page + 1))
    done
  fi
  updatedAgentdeckPin="$before/agentdeck-pin.json"
  cp "$agentdeckPin" "$updatedAgentdeckPin"
  for spec in 'daemon:npm-v' 'plugin:streamdeck-v'; do
    IFS=: read -r component prefix <<<"$spec"
    release_json="$(jq -cs --arg prefix "$prefix" '
      add
      | map(select(.draft == false and .prerelease == false)
            | select(.tag_name | test("^" + $prefix + "[0-9]+\\.[0-9]+\\.[0-9]+$")))
      | max_by(.tag_name | ltrimstr($prefix) | split(".") | map(tonumber))
    ' "$releasePages")"
    if [[ "$release_json" == null ]]; then
      echo "error: $agentdeckRepo has no stable ${prefix}X.Y.Z release" >&2
      exit 1
    fi
    tag="$(jq -er '.tag_name' <<<"$release_json")"
    version="${tag#"$prefix"}"
    oldTag="$(jq -er --arg component "$component" '.[$component].tag' "$agentdeckPin")"
    oldVersion="${oldTag#"$prefix"}"
    if [[ "$version" == "$oldVersion" ]]; then
      echo "==> AgentDeck $component: $version (current)"
      continue
    fi
    if ! versionNewer "$version" "$oldVersion"; then
      echo "==> AgentDeck $component: keeping $oldVersion (upstream: $version)"
      continue
    fi
    if [[ "$component" == daemon ]]; then
      url="https://codeload.github.com/$agentdeckRepo/tar.gz/refs/tags/$tag"
      agentdeckDaemonVersion="$version"
    else
      asset="$(jq -er '.plugin.asset' "$agentdeckPin")"
      if ! jq -e --arg asset "$asset" 'any(.assets[]; .name == $asset)' <<<"$release_json" >/dev/null; then
        echo "error: $agentdeckRepo release $tag does not provide $asset" >&2
        exit 1
      fi
      url="https://github.com/$agentdeckRepo/releases/download/$tag/$asset"
    fi
    hash="$(nix store prefetch-file --json "$url" | jq -er '.hash')"
    jq --arg component "$component" --arg tag "$tag" --arg hash "$hash" \
      '.[$component] += { tag: $tag, hash: $hash }' \
      "$updatedAgentdeckPin" > "$before/agentdeck-release-pin.json"
    cat "$before/agentdeck-release-pin.json" > "$updatedAgentdeckPin"
    agentdeckMoveLines+=("    agentdeck $component: $oldVersion -> $version")
  done
  if (( ${#agentdeckMoveLines[@]} > 0 )); then
    cat "$updatedAgentdeckPin" > "$agentdeckPin"
  fi
fi

unchanged=true
for file in "${versionFiles[@]}"; do
  /usr/bin/cmp -s "$before/$file" "$file" || unchanged=false
done
if [[ "$unchanged" == true ]]; then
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
  (( ${#opendeckMoveLines[@]} > 0 )) && printf '%s\n' "${opendeckMoveLines[@]}"
  (( ${#agentdeckMoveLines[@]} > 0 )) && printf '%s\n' "${agentdeckMoveLines[@]}"
else
  git --no-pager diff --stat -- "${versionFiles[@]}" || true
fi
if (( ${#heldLines[@]} > 0 )); then
  echo "==> Held back" >&2
  printf '%s\n' "${heldLines[@]}" >&2
fi

# Everything from here to the final activation is a pure build: a failure leaves
# the Mac untouched and the lock change still sitting in the working tree for
# inspection.
echo
echo "==> Checking"
nix flake check --impure

# Source release updates may change fixed-output dependency hashes. Refresh
# only known dependency derivations for pins moved by this run, using Nix's
# verified dependency lockfile downloads. Four bounded attempts cover the
# panel dependency, Manager's dependent Go fetch, and a final checked build.
# Patch failures and all other build errors remain fatal.
buildSystem() {
  nix build --no-link --keep-going --impure ".#darwinConfigurations.${host}.system" 2>&1 | tee "$before/build.log"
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
  dependencySpecs=()
  if (( ${#sourceMoveLines[@]} > 0 )); then
    dependencySpecs+=(
      "$cliProxyPin:gateway:vendorHash:cli-proxy-api-local:go-modules"
      "$cliProxyPin:manager:vendorHash:cpa-manager-plus-local:go-modules"
      "$cliProxyPin:manager:npmDepsHash:cpa-manager-plus-local-panel:npm-deps"
      "$cliProxyPin:manager:lockHash:cpa-manager-plus-local:npm-lock"
    )
  fi
  if [[ -n "$agentdeckDaemonVersion" ]]; then
    dependencySpecs+=("$agentdeckPin:daemon:pnpmDepsHash:agentdeck:pnpm-deps:$agentdeckDaemonVersion")
  fi
  for spec in "${dependencySpecs[@]}"; do
    IFS=: read -r pinFile component field package suffix version <<<"$spec"
    if [[ -z "$version" ]]; then
      version=$(jq -er --arg component "$component" '.[$component].version' "$pinFile")
    fi
    dependencyHash=$(/usr/bin/awk -v pattern="-${package}-${version}-${suffix}.drv" '
      /hash mismatch in fixed-output derivation/ { found = index($0, pattern) > 0 }
      found && $1 == "got:" { print $2; exit }' "$before/build.log")
    if [[ "$dependencyHash" =~ ^sha256-[A-Za-z0-9+/]{43}=$ ]]; then
      jq --arg component "$component" --arg field "$field" --arg hash "$dependencyHash" \
        '.[$component][$field] = $hash' "$pinFile" > "$before/dependency-pin.json"
      cat "$before/dependency-pin.json" > "$pinFile"
      movedHash=true
    fi
  done
  if [[ "$movedHash" != true || "$attempt" == 4 ]]; then
    exit 1
  fi
  echo "==> Pinned dependency hashes refreshed; checking the build again"
done

if [[ "$dryRun" == true ]]; then
  echo
  echo "==> Built successfully; not activating (--dry-run)"
  echo "    Review the diff of ${versionFiles[*]}, then run ./scripts/rebuild.sh"
  exit 0
fi

echo
echo "==> Activating"
"$repository/scripts/rebuild.sh" "$host"

# ── Land the lock bump ──────────────────────────────────────────────────────
# A lock bump that only lives in this working tree is a machine that no longer
# matches its own repository: every later nix invocation warns about a dirty
# tree, and a wiped machine would rebuild yesterday's versions. By this point
# the change has earned its commit — checked, built, and activated above, which
# is the same activate-before-commit bar AGENTS.md sets for any change — so
# land it the only way changes land here: a branch, a PR, and a squash-merge.
# Direct pushes to main are not allowed, and that rule is not this script's to
# bend.
#
# Deliberately absent on --dry-run, whose whole point is leaving the diff in
# the tree for inspection.
echo
echo "==> Landing the version bump on main"

if git diff --quiet HEAD -- "${versionFiles[@]}"; then
  echo "    ${versionFiles[*]} already match HEAD; nothing to land"
  exit 0
fi

# Refuse to automate a commit while unrelated tracked changes sit in the tree:
# branch-switching would drag them along, and an automated commit must never
# sweep in work it does not own. Untracked files are fine — committing only
# the version files cannot pick them up.
excludes=()
for file in "${versionFiles[@]}"; do
  excludes+=(":(exclude)$file")
done
if ! git diff --quiet HEAD -- . "${excludes[@]}"; then
  echo "error: tracked changes besides ${versionFiles[*]} are in the tree." >&2
  echo "The system IS activated, but the version bump is NOT landed." >&2
  echo "Commit or stash the other changes, then land the bump via a PR." >&2
  exit 1
fi

startBranch="$(git branch --show-current)"
if [[ -z "$startBranch" ]]; then
  echo "error: detached HEAD; not landing automatically." >&2
  echo "The system IS activated. Land flake.lock via a PR from a branch." >&2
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
  git show HEAD:flake.lock > "$headLock"
  moved="$(
    (( ${#goMoveLines[@]} > 0 )) && printf '%s\n' "${goMoveLines[@]}"
    (( ${#tagMoveLines[@]} > 0 )) && printf '%s\n' "${tagMoveLines[@]}"
    (( ${#sourceMoveLines[@]} > 0 )) && printf '%s\n' "${sourceMoveLines[@]}"
    (( ${#opendeckMoveLines[@]} > 0 )) && printf '%s\n' "${opendeckMoveLines[@]}"
    (( ${#agentdeckMoveLines[@]} > 0 )) && printf '%s\n' "${agentdeckMoveLines[@]}"
    (( ${#heldLines[@]} > 0 )) && printf '%s\n' "${heldLines[@]}"
    describeLockMoves "$headLock" || echo "    (listing failed)"
  )"
  rm -f "$headLock"
fi

# The commit title names the lock only when the lock moved; a run that moved
# only a pin file must not be recorded as a flake input update.
title="chore(flake): update inputs"
if git diff --quiet HEAD -- flake.lock; then
  title="chore(pins): update pinned versions"
fi

branch="chore/flake-lock-$(date +%Y%m%d-%H%M%S)"
git switch -c "$branch"
git add "${versionFiles[@]}"
git commit -m "$title" -m "Moved:
${moved}

Landed by scripts/update.sh after nix flake check, a full system build,
and activation on the machine that ran the update."
git push -u origin "$branch"
gh pr create \
  --title "$title" \
  --body "Moved:

${moved}

Automated by \`scripts/update.sh\`: the versions were moved, \`nix flake check\` passed, the system built, and the result was activated before this commit was created."
# --delete-branch also checks the default branch out afterwards and pulls it,
# so a run started from main ends on an up-to-date main with a clean tree.
gh pr merge --squash --delete-branch

if [[ "$startBranch" != "$(git branch --show-current)" ]] \
  && git show-ref --quiet "refs/heads/$startBranch"; then
  git switch "$startBranch"
fi

echo
echo "==> Landed: $(git log --oneline -1 origin/main 2>/dev/null || true)"
