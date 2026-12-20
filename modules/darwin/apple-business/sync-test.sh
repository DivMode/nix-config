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

echo 'first @REQUIREMENT@' > profile
echo fixture-bootstrap > token
echo fixture-network > warp-token
AB_MISSING=onePassword.travelWarpReference AB_SERIAL= record 2>incomplete
grep -Fq "travelSerial is unset" incomplete
grep -Fq "onePassword.travelWarpReference" incomplete
[[ ! -e calls ]]
echo 'PASS: incomplete settings warn about the missing serial and stop before OpenTofu'
AB_CONNECT_HOST=https://other.example.invalid record 2>error
grep -Fq 'invalid travel configuration field ConnectHost' log
AB_FALLBACK_HOST=http://access.example.invalid record 2>error
grep -Fq 'ConnectFallbackHost must be an HTTPS origin' error
AB_FALLBACK_HOST=https://access.example.invalid/path record 2>error
grep -Fq 'Invalid Connect origin' error
[[ ! -e calls ]]
record
check
echo 'PASS: reject invalid origins and verify private Access headers and the first Connect cache on the mini'
[[ -s applied.sha256 ]]
# Force fresh evidence of success even on a skip.
: > stamp
record
check
[[ $(<calls) == $'init\napply' ]]

echo 'changed @REQUIREMENT@' > profile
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

echo fixture-rotated > token
before=$(grep -c '^apply$' calls)
record
check
[[ $(grep -c '^apply$' calls) == $((before+1)) ]]
export AB_BOOTSTRAP_READER=
record
check
[[ $(grep -c '^apply$' calls) == $((before+2)) ]]
echo 'PASS: rotating or dropping enrollment changes the digest and re-applies'
echo fixture-network-rotated > warp-token
record
check
[[ $(grep -c '^apply$' calls) == $((before+3)) ]]
echo 'PASS: WARP rotation re-applies even after dropping the bootstrap profile'

# A read may fail after the API already accepted the create.
echo 'changed-again @REQUIREMENT@' > profile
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
# recovery copy on stderr. Keep it intact for recovery, outside the log.
echo 'another change @REQUIREMENT@' > profile
touch write-error
chmod 0644 log
record 2>error
grep -qx 'partial' errored.tfstate
[[ $(stat -c %a errored.tfstate) == 600 && ! -e applied.sha256 ]]
[[ $(stat -c %a log) == 600 ]]
[[ $(stat -c %a emergency.tfstate) == 600 ]]
jq -e --arg expected "$(<warp-token)" '.serial == 7 and .resources[0].profile == $expected' emergency.tfstate
if grep -Eq 'fixture-|"resources"' log || grep -q '"resources"' error; then
  echo 'recovery disclosed credentials or printed state during activation' >&2
  exit 1
fi
grep -Fq "$PWD/emergency.tfstate" log
grep -Fq 'tofu state push' log
before=$(<calls)
mv errored.tfstate partial-backup
mv write-error backend-fixed
record 2>error
if check 2>refusal || [[ $(<calls) != "$before" ]]; then
  echo 'sync proceeded with unresolved state' >&2
  exit 1
fi
echo 'PASS: the emergency dump survives outside the log and unsaved state blocks syncs'
