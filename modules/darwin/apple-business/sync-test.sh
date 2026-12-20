#!/usr/bin/env bash
set -euo pipefail
gate=$1 sync=$2
since=$(date +%s)
record() {
  bash "$gate" record stamp log "$sync" sync
  [[ -z $(find . -maxdepth 1 -name 'run.*') ]]
}
check() {
  bash "$gate" check stamp log "$since"
}

echo first > profile
record
check
[[ -s applied.sha256 ]]
# Force fresh evidence of success even on a skip.
: > stamp
record
check
[[ $(<calls) == $'init\napply' ]]

echo changed > profile
touch fail
record 2>error
[[ ! -e applied.sha256 ]]
if check 2>refusal; then
  echo "rebuild accepted a failed Apple Business apply" >&2
  exit 1
fi
grep -q 'nix-apple-business' refusal
grep -q 'apply refused' log
if grep -q 'fixture-' log error; then
  echo "credential escaped to the log" >&2
  exit 1
fi

mv fail recovered
record
check
[[ -s applied.sha256 && $(grep -c '^apply$' calls) == 3 ]]
echo 'PASS: unchanged sync skips init, failed apply is retried and fails the rebuild check'

# The Studio's profile test must never destroy the deployed objects or
# invalidate the last successful deployment.
before=$(<applied.sha256)
echo sample > probe
"$sync" test-apply "$PWD/probe"
"$sync" test-destroy "$PWD/probe"
[[ $(<applied.sha256) == "$before" && $(tail -1 calls) == destroy ]]
echo 'PASS: the profile probe uses separate state and leaves the sync hash intact'
