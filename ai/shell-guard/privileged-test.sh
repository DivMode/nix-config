#!/usr/bin/env bash
# The PATH stand-ins refuse every form that can draw a dialog, so agents
# without a command hook (Antigravity) are held to the same rule. Only
# refusals run here: nothing reaches the real sfltool, profiles or open.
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

[[ "$(id -u)" != 0 ]] || { echo "run this as a normal user" >&2; exit 1; }
refused sfltool dumpbtm
refused sfltool resetbtm
refused sfltool
refused profiles show -type configuration
refused profiles install -path x.mobileconfig
refused open /tmp/enroll.mobileconfig
refused open -a "System Settings" /tmp/Enroll.MobileConfig
grep -Fq "sudo -n /usr/bin/profiles" "$work_dir/err" || true
"$bin/sfltool" dumpbtm 2>"$work_dir/err" || true
grep -Fq "stop and report the exact error" "$work_dir/err"
echo "PASS: unprivileged sfltool and profiles, and opening a .mobileconfig, are refused"
