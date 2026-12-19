#!/usr/bin/env bash
# Print the exact commit safe to build. Only freshly fetched branches count.
set -euo pipefail

repository="$1"
refuse() {
  echo "error: $1" >&2
  echo 'Commit your changes on a branch, run git push -u origin <branch>, then rerun ./scripts/rebuild.sh.' >&2
  exit 1
}

changes=$(git -C "$repository" status --porcelain --untracked-files=all)
[[ -z "$changes" ]] || refuse "uncommitted changes in $repository (including untracked files)."
revision=$(git -C "$repository" rev-parse --verify --quiet HEAD) || refuse "no commit to activate."
git -C "$repository" fetch --quiet --prune --no-tags origin '+refs/heads/*:refs/remotes/origin/*' ||
  refuse "could not fetch origin to verify the activation commit."
branches=$(git -C "$repository" for-each-ref --contains="$revision" --format='%(refname)' refs/remotes/origin/)
[[ -n "$branches" ]] || refuse "HEAD ($revision) is not on origin."
echo "$revision"
