#!/usr/bin/env bash
# Exercise the activation gate against a local origin, never GitHub.
set -euo pipefail

# A calling hook can export variables pointing at the real checkout.
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars)
check="$(dirname "$0")/require-pushed.sh"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT
repo="$work_dir/checkout"
origin="$work_dir/origin.git"
git init -q -b topic "$repo"
git -C "$repo" -c user.name=Fixture -c user.email=test@example.invalid commit -q --allow-empty -m base
git init -q --bare "$origin"
git -C "$repo" remote add origin "$origin"

refused() {
  if "$check" "$repo" >"$work_dir/output" 2>&1 || ! grep -Fq "$1" "$work_dir/output"; then
    echo "expected refusal for $1" >&2
    cat "$work_dir/output" >&2
    exit 1
  fi
}

# A stale tracking ref for a deleted branch must not count.
git -C "$repo" update-ref refs/remotes/origin/stale HEAD
refused "not on origin"
git -C "$origin" fetch -q "$repo" HEAD:refs/heads/other
revision=$("$check" "$repo")
[[ "$revision" == "$(git -C "$repo" rev-parse HEAD)" ]]
echo untracked > "$repo/new"
refused "uncommitted"
git -C "$repo" add new
refused "uncommitted"
echo "PASS: unpushed HEAD refused, pushed HEAD allowed, untracked and staged changes refused"
