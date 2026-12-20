#!/usr/bin/env bash
# Exercise the real activation script without calling the system pmset.
set -euo pipefail

script="$(dirname "$0")/power.sh"
work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT
cat >"$work_dir/pmset" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
dir=$(dirname "$0")
case "$*" in
  "-g cap") cat "$dir/cap" ;;
  "-g custom") printf 'AC Power:\n'; cat "$dir/current" ;;
  "-c "*)
    echo "$*" >>"$dir/writes"
    printf ' %s %s\n' "$2" "$3" >"$dir/current" ;;
  *) exit 1 ;;
esac
FAKE
chmod +x "$work_dir/pmset"

printf 'Capabilities for AC Power:\n autorestart\n autorestartatconnect\n' >"$work_dir/cap"
printf ' autorestartatconnect 0\n autorestart 1\n' >"$work_dir/current"
/bin/bash "$script" 1 "$work_dir/pmset"
/bin/bash "$script" 1 "$work_dir/pmset"
[[ "$(<"$work_dir/writes")" == "-c autorestartatconnect 1" ]]
echo "PASS: supported Mac enables only start on connect, once"

printf 'Capabilities for AC Power:\n autorestart\n' >"$work_dir/cap"
printf ' autorestart 0\n' >"$work_dir/current"
: >"$work_dir/writes"
/bin/bash "$script" 1 "$work_dir/pmset" >"$work_dir/message"
grep -q 'pmset -g cap has no autorestartatconnect.*restart after power failure is on' "$work_dir/message"
[[ "$(<"$work_dir/writes")" == "-c autorestart 1" ]]
echo "PASS: unsupported Mac enables only restart after failure and explains why"
