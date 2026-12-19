#!/usr/bin/env bash
# Real histories, with only GitHub's commit-to-PR lookup supplied locally.
set -euo pipefail
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars)
check="$(dirname "$0")/require-live-ancestor.sh"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT
repo="$work_dir/checkout"
export NIX_CONFIG_LIVE_VERSION_JSON="$work_dir/version.json"
git init -q -b main "$repo"
commit() {
  git -C "$repo" -c user.name=Fixture -c user.email=test@example.invalid commit -qam "$1"
}
echo base > "$repo/pin"
git -C "$repo" add pin
commit base
git -C "$repo" switch -qc delivery
echo v1 > "$repo/pin"
commit delivery
live=$(git -C "$repo" rev-parse HEAD)
printf '{"configurationRevision":"%s"}\n' "$live" > "$NIX_CONFIG_LIVE_VERSION_JSON"

gh() {
  [[ "$1" == api && "$*" == *"repos/{owner}/{repo}/commits/$live/pulls"* ]] || return 1
  [[ -n "$pulls" ]] || return 1
  echo "$pulls"
}
export -f gh
export live pulls=""
refused() {
  if "$check" "$repo" >"$work_dir/output" 2>&1 || ! grep -Fq "live commit" "$work_dir/output"; then
    echo "expected refusal for $1" >&2
    cat "$work_dir/output" >&2
    exit 1
  fi
}

"$check" "$repo" # Local ancestor.
git -C "$repo" switch -q main
git -C "$repo" merge --squash -q delivery
commit squash
"$check" "$repo" # Offline, merging the old commit changes nothing.
echo v2 > "$repo/pin"
commit next
refused "conflict while offline"
pulls='[{"merged_at":null,"base":{"ref":"main"}},{"merged_at":"2026-12-18","base":{"ref":"topic"}}]'
refused "open PR or merge to another base"
pulls='[{"merged_at":"2026-12-18","base":{"ref":"main"}}]'
"$check" "$repo"
# Fetch only main into a new repo, as after the delivery commit was pruned.
git init -q -b main "$work_dir/fresh"
git -C "$work_dir/fresh" fetch -q "$repo" main
repo="$work_dir/fresh"
git -C "$repo" switch -q --detach FETCH_HEAD
if git -C "$repo" cat-file -e "$live"; then exit 1; fi
"$check" "$repo"
pulls=""
refused "missing live object while offline"
"$check" "$repo" --replace-live 2>"$work_dir/override"
grep -Fq "replacing live generation" "$work_dir/override"
echo "PASS: ancestor, unchanged merge, squash to main and missing live object checked"
