#!/usr/bin/env bash
#
# Refuse to activate a checkout that does not contain the live system's commit.
#
# On 2026-12-03 one session activated an unmerged branch. Two minutes later
# another session activated a different branch, silently undoing that change.
# Being current with origin/main cannot protect an unmerged live commit.
#
# Usage: require-live-ancestor.sh <repository> [--replace-live]

set -euo pipefail

repository="$1"

# HEAD contains the live source ($1, a commit or a tree) when it is an
# ancestor, or when merging it into HEAD would change nothing (from the
# merge base, or from $2, the dirty tree's base commit). The merge covers a
# rebased branch (require-current-main.sh makes sessions rebase, rewriting the
# commit they activated) and a merge commit's own conflict resolution.
merge_unchanged() {
  local merged
  merged=$(git -C "$repository" merge-tree --write-tree ${2:+--merge-base="$2"} HEAD "$1" 2>/dev/null) || return 1
  [[ "${merged%%$'\n'*}" == "$(git -C "$repository" rev-parse 'HEAD^{tree}')" ]]
}

ancestor() {
  git -C "$repository" merge-base --is-ancestor "$1" HEAD 2>/dev/null
}

# require-current-main.sh has checked that HEAD includes origin/main. A
# squash there can supersede the live pin even after its branch is pruned.
merged_on_main() {
  (cd "$repository" && gh api "repos/{owner}/{repo}/commits/$1/pulls" --paginate) |
    jq -es 'any(.[][]; .merged_at != null and .base.ref == "main")' >/dev/null
}

darwin_version_json="${NIX_CONFIG_LIVE_VERSION_JSON:-/run/current-system/darwin-version.json}"
live_revision=
if [[ -e "$darwin_version_json" ]] && ! live_revision=$(jq -r '.configurationRevision // empty' "$darwin_version_json" 2>/dev/null); then
  if [[ "${2:-}" != --replace-live ]]; then
    printf 'error: could not read the live revision from %s. Pass --replace-live for a deliberate rollback.\n' "$darwin_version_json" >&2
    exit 1
  fi
  live_revision=
fi

if [[ "${2:-}" == --replace-live ]]; then
  printf 'warning: replacing live generation (%s)\n' "${live_revision:-revision unavailable}" >&2
  exit 0
fi

if [[ -z "$live_revision" ]]; then
  echo "warning: the live generation has no recorded revision; allowing activation" >&2
  exit 0
fi

if [[ "$live_revision" == *-dirty ]]; then
  live_base="${live_revision%-dirty}"
  live_source_json="${NIX_CONFIG_LIVE_SOURCE_JSON:-/run/current-system/etc/nix-config/source.json}"
  if live_source=$(jq -ce --arg revision "$live_revision" '
    select(.revision == $revision
      and (.tree | strings | test("^[0-9a-f]{40}([0-9a-f]{24})?$"))
      and (.checkout | strings | startswith("/")))
  ' "$live_source_json" 2>/dev/null); then
    live_checkout=$(printf '%s\n' "$live_source" | jq -r '.checkout')
    live_tree=$(printf '%s\n' "$live_source" | jq -r '.tree')
    # The activated tree was committed in HEAD's history, HEAD itself included
    # (nixup activates its pins, then commits them; a later commit may change
    # the same pins, which would make the merges below conflict).
    if git -C "$repository" rev-list --format=%T --no-commit-header HEAD | grep -Fx -- "$live_tree" >/dev/null; then
      exit 0
    fi
    # A different checkout must contain both the base and its dirty delta.
    if { ancestor "$live_base" || merge_unchanged "$live_base"; } &&
      { [[ "$live_checkout" == "${NIX_CONFIG_CHECKOUT_ID:-}" ]] || merge_unchanged "$live_tree" "$live_base"; }; then
      exit 0
    fi
    printf 'error: cannot replace dirty live generation based on %s from checkout %s.\n' "$live_base" "$live_checkout" >&2
  else
    printf 'error: no readable source metadata for dirty live generation based on %s at %s.\n' "$live_base" "$live_source_json" >&2
  fi
elif [[ "$live_revision" =~ ^[0-9a-f]{40}([0-9a-f]{24})?$ ]] &&
  { ancestor "$live_revision" || merged_on_main "$live_revision"; }; then
  exit 0
elif ! live_commit=$(git -C "$repository" rev-parse --verify --quiet --end-of-options "$live_revision^{commit}"); then
  printf 'error: live commit %s is not in this repository.\n' "$live_revision" >&2
elif merge_unchanged "$live_commit"; then
  exit 0
else
  printf 'error: this checkout does not contain live commit %s.\n' "$(git -C "$repository" show -s --format='%h (%s)' "$live_commit")" >&2
  branches=$(git -C "$repository" branch -r --contains "$live_commit" --list 'origin/*' --format='%(refname:lstrip=2)' | sed '/^origin\/HEAD$/d')
  if [[ -n "$branches" ]]; then
    printf 'Branches on origin containing it:\n%s\n' "$branches" >&2
  else
    echo "No branch on origin contains it." >&2
  fi
fi

echo "Rebase onto the live commit (fetch it first if needed), wait for it to merge, or pass --replace-live for a deliberate rollback." >&2
exit 1
