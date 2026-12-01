[[ -n ${HOME:-} && -f $HOME/.agentdeck/daemon.json ]] || exit 0
registry=$(jq -ers '
  select(length == 1) | .[0]
  | (.port | select(type == "number" and . >= 1 and . <= 65535 and . == floor) | floor) as $port
  | (.pid | select(type == "number" and . > 1 and . == floor) | floor) as $pid
  | [$port, $pid] | @tsv
' "$HOME/.agentdeck/daemon.json" 2>/dev/null) || exit 0
read -r port daemon_pid <<< "$registry"
daemon="http://127.0.0.1:$port"
curl_options=(--disable --silent --noproxy '*' --connect-timeout 0.2)

# A stale registry can point to another listener, including another user's daemon.
curl "${curl_options[@]}" --fail --max-time 0.3 "$daemon/health" 2>/dev/null |
  jq -es --argjson port "$port" --argjson pid "$daemon_pid" \
    'length == 1 and (.[0] | .status == "ok" and .mode == "daemon" and .port == $port and .pid == $pid)' \
    >/dev/null 2>&1 || exit 0

# The supervisor is our parent. The client may retain its command shell
# between the supervisor and the agent process AgentDeck wants to identify.
# Claude background jobs launch the versioned binary directly.
pid=$PPID
pid_header=()
for _ in 1 2 3; do
  process=$(ps -ww -o ppid=,comm= -p "$pid" 2>/dev/null) || break
  read -r parent executable <<< "$process"
  name=${executable##*/}
  if [[ $name == claude || $name == codex || $executable =~ /claude/versions/[0-9]+\.[0-9]+\.[0-9]+[^/]*$ ]]; then
    pid_header=(--header "X-AgentDeck-Pid: $pid")
    break
  fi
  (( parent > 1 )) || break
  pid=$parent
done

curl "${curl_options[@]}" --max-time 0.8 \
  --header 'Content-Type: application/json' "${pid_header[@]}" \
  --data-binary @- "$daemon/hooks/$1" >/dev/null 2>&1 || true
