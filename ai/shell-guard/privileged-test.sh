#!/usr/bin/env bash
# The PATH stand-ins refuse every sfltool and profiles call that reaches them,
# and opening a .mobileconfig, so agents without a command hook (Antigravity)
# are held to the same rule. Only refusals run here: nothing reaches the real
# sfltool, profiles or open.
set -euo pipefail

bin="$(cd "$(dirname "$0")/bin" && pwd)"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT

refused() {
  if "$bin/$1" "${@:2}" 2>"$work_dir/err"; then
    echo "expected a refusal: $*" >&2
    exit 1
  fi
  grep -Fq "agent guard:" "$work_dir/err"
}

refused sfltool dumpbtm
grep -Fq "sudo -n /usr/bin/sfltool <read>" "$work_dir/err"
grep -Fq "stop and report the exact error" "$work_dir/err"
refused sfltool resetbtm
refused sfltool
refused profiles show -type configuration
grep -Fq "sudo -n /usr/bin/profiles <read>" "$work_dir/err"
refused profiles install -path x.mobileconfig
refused open /tmp/enroll.mobileconfig
refused open -a "System Settings" /tmp/Enroll.MobileConfig
echo "PASS: every sfltool and profiles call through PATH, and opening a .mobileconfig, is refused"
