#!/usr/bin/env bash
set -euo pipefail
command=$1
apply() {
  "$command" apply
}
echo fixture-travel > token
echo fixture-network > warp-token
if AB_STUDIO_TOKEN_ITEM=00000000000000000000000001 apply 2>error; then
  echo 'Accepted the Studio token item for travel delivery' >&2
  exit 1
fi
grep -Fq 'Studio token item' log
echo fixture-StudioToken > token
if apply 2>error; then
  echo 'Accepted a copy of the Studio token in a different item' >&2
  exit 1
fi
grep -Fq 'Studio token value' log
echo fixture-travel > token
if AB_MISSING=onePassword.travelWarpReference apply 2>incomplete; then exit 1; fi
grep -Fq "onePassword.travelWarpReference" incomplete
if AB_CONNECT_HOST=https://other.example.invalid apply 2>error; then exit 1; fi
grep -Fq 'invalid travel configuration field ConnectHost' log
if AB_FALLBACK_HOST=http://access.example.invalid apply 2>error; then exit 1; fi
grep -Fq 'ConnectFallbackHost must be an HTTPS origin' error
if AB_FALLBACK_HOST=https://access.example.invalid/path apply 2>error; then exit 1; fi
grep -Fq 'Invalid Connect origin' error
[[ ! -e calls ]]
apply
[[ -z $(find . -maxdepth 1 -name 'run.*') ]]
[[ $(<calls) == $'init\napply' ]]
echo 'PASS: private Access headers and first Connect cache, no temporary credentials left'
if "$command" sync 2>error || "$command" destroy 2>error; then exit 1; fi
touch fail
if apply 2>error; then exit 1; fi
grep -q 'apply refused' log
if grep -q 'fixture-' log error; then exit 1; fi
mv fail recovered
echo 'PASS: manual only, private diagnostics, standing travel access'

# A failed backup can leave an incomplete file and the only complete
# recovery copy on stderr. Keep it intact for recovery, outside the log.
touch write-error
chmod 0644 log
if apply 2>error; then exit 1; fi
grep -qx 'partial' errored.tfstate
[[ $(stat -c %a errored.tfstate) == 600 ]]
[[ $(stat -c %a log) == 600 ]]
[[ $(stat -c %a emergency.tfstate) == 600 ]]
jq -e --arg expected "$(<warp-token)" '.serial == 7 and .resources[0].profile == $expected' emergency.tfstate
if grep -Eq 'fixture-|"resources"' log || grep -q '"resources"' error; then
  echo 'recovery disclosed credentials or printed state during the command' >&2
  exit 1
fi
grep -Fq "$PWD/emergency.tfstate" log
grep -Fq 'tofu state push' log
before=$(<calls)
mv errored.tfstate partial-backup
mv write-error backend-fixed
if apply 2>refusal || [[ $(<calls) != "$before" ]]; then
  echo 'apply proceeded with unresolved state' >&2
  exit 1
fi
echo 'PASS: the emergency dump survives outside the log and unsaved state blocks apply'
