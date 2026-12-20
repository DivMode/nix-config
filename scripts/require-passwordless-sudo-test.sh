#!/usr/bin/env bash
# Exercise the passwordless-sudo gate against a stand-in sudo, never the real one.
set -euo pipefail

check="$(dirname "$0")/require-passwordless-sudo.sh"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT

# Stand-in sudo: accepts only the exact noninteractive probe.
fake() {
  printf '#!/usr/bin/env bash\n[[ "$*" == "-n -k /usr/bin/true" ]] || { echo "unexpected: $*" >&2; exit 3; }\n%s\n' "$2" >"$work_dir/$1"
  chmod +x "$work_dir/$1"
}
fake refusing 'echo "sudo: a password is required" >&2; exit 1'
fake allowing 'exit 0'

if "$check" "$work_dir/refusing" >"$work_dir/output" 2>&1; then
  echo "expected refusal when sudo needs a password" >&2
  exit 1
fi
grep -Fq 'sudo: a password is required' "$work_dir/output"
grep -Fq 'modules/darwin/sudo.nix' "$work_dir/output"
"$check" "$work_dir/allowing" >"$work_dir/output" 2>&1
[[ ! -s "$work_dir/output" ]]
echo "PASS: a sudo that needs a password stops the rebuild with its exact error; passwordless sudo passes silently"
