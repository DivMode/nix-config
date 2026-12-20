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

mv terraform.tfstate lost.tfstate
record
check
[[ -s terraform.tfstate && $(tail -1 calls) == apply ]]
echo 'PASS: lost state triggers reconciliation despite a matching hash'

# A read may fail after the API already accepted the create.
echo changed-again > profile
touch create-error
record 2>error
before=$(<calls)
mv create-error read-fixed
record 2>error
if check 2>refusal || [[ $(<calls) != "$before" ]]; then
  echo "sync retried an ambiguous create" >&2
  exit 1
fi
"$sync" apply
record
check
echo 'PASS: a failed create blocks automatic retries until manual reconciliation'

# A failed backup can leave an incomplete file and the only complete
# recovery copy on stderr. It belongs in the protected log alone.
echo 'another change' > profile
touch write-error
chmod 0644 log
record 2>error
grep -qx 'partial' errored.tfstate
[[ $(stat -c %a errored.tfstate) == 600 && ! -e applied.sha256 ]]
[[ $(stat -c %a log) == 600 ]]
grep -Fxq '{"version":4,"serial":7,"resources":[]}' log
if grep -Eq 'fixture-' log || grep -q '"resources"' error; then
  echo 'recovery disclosed credentials or printed state during activation' >&2
  exit 1
fi
grep -Fq "$PWD/errored.tfstate" log
grep -Fq 'tofu state push' log
before=$(<calls)
mv write-error backend-fixed
record 2>error
if check 2>refusal || [[ $(<calls) != "$before" ]]; then
  echo 'sync proceeded with unresolved state' >&2
  exit 1
fi
echo 'PASS: the protected log preserves the emergency dump and unsaved state blocks syncs'
