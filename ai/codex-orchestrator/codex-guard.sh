# PreToolUse hook for Codex jobs Claude delegates through /codex-orchestrator:codex-delegate.
# Packaged by ai/hooks with writeShellApplication (strict mode, shellcheck, Git and jq on PATH),
# so this file has no shebang.
#
# Delegated jobs run without a sandbox. A worker commits and pushes its own named branch, so its
# work is on GitHub (owner, 2026-12-19). This hook rejects pushing the default branch, rewriting
# history, pull request writes, shipping, and deploying before the command runs: those are the
# coordinator's job after review. Machine-managed requirements load it for every session; only
# delegated launches set the environment gate.
#
# Each command is split into simple commands. Quotes, parentheses, and redirections become
# spaces, so `bash -c '...'`, `$(...)`, `env X=1 ...`, and `cmd>/dev/null` expose their words. For
# each known tool the hook then reads the real subcommand, skipping options and their values.
# `git stash push`, `git push -u origin HEAD:agent/x`, and `gh pr view` stay allowed, while
# `git -C dir push origin main` and `just --justfile f ship` are refused. A segment whose command is
# `rg` or `grep` is a text search and is skipped. Known limits: a mention such as
# `echo "git rebase"` is refused (harmless), and an interpreter one-liner or a script that runs
# these internally gets through. This guards against mistakes, not a determined bypass.

[[ "${CODEX_ORCHESTRATOR_DELEGATED:-}" == "1" ]] || exit 0

deny() {
  jq -n --arg r "delegated Codex job: $1. Commit and push your own named branch; the coordinator reviews it, opens the pull request and merges" \
    '{hookSpecificOutput: {hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: $r}}'
  exit 0
}

# Print the first argument at or after index $1 that is not an option, skipping the values of
# the options named in $2 (a space-separated list). Reads the global array `w`.
subcommand() {
  local i="$1" valued=" $2 "
  while ((i < ${#w[@]})); do
    case "${w[i]}" in
      --*=*) ;;
      -*)
        if [[ $valued == *" ${w[i]} "* ]]; then i=$((i + 1)); fi
        ;;
      *)
        printf '%s' "${w[i]}"
        return
        ;;
    esac
    i=$((i + 1))
  done
}

# Resolve the remote in the checkout the push targets. A missing or
# dangling remote HEAD cannot establish that a destination is safe.
push_remote() {
  local head
  [[ -z "$remote" && "$1" =~ ^[[:alnum:]_][[:alnum:]_./-]*$ ]] || deny "use a literal named remote"
  remote="$1"
  git "${repo[@]}" remote get-url --push -- "$remote" >/dev/null 2>&1 || deny "unknown push remote"
  head="$(git "${repo[@]}" symbolic-ref --quiet "refs/remotes/$remote/HEAD" 2>/dev/null)" ||
    deny "cannot resolve the remote default branch"
  [[ "$head" == "refs/remotes/$remote/"* ]] || deny "cannot resolve the remote default branch"
  git "${repo[@]}" show-ref --verify --quiet "$head" || deny "cannot resolve the remote default branch"
  default="${head#"refs/remotes/$remote/"}"
}

export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1

input="$(cat)"
# A broken payload or dependency is not a policy denial. Only a readable,
# specifically forbidden command may be refused, always through exit-0 JSON.
if ! cmd="$(printf '%s' "$input" | jq -r '
  select(type == "object") | .tool_input | select(type == "object") | .command |
  if type == "string" then .
  elif type == "array" and all(.[]; type == "string") then join(" ")
  else empty end
' 2>/dev/null)"; then
  exit 0
fi
[[ -n "$cmd" ]] || exit 0

# Never eval the command. Keep a marker for backtick expansion even after
# splitting command substitutions into words.
cwd="$(jq -r '.cwd // "."' <<<"$input")"
workdir="$(jq -r '.tool_input.workdir // .tool_input.cwd // "."' <<<"$input")"
dirs=(-C "$cwd" -C "$workdir")
cmd="${cmd//\`/\$ }"
segments="$(printf '%s\n' "$cmd" | tr ';&|' '\n' | tr "\"'()<>" ' ')"
while IFS= read -r seg; do
  read -ra w <<<"$seg"
  ((${#w[@]})) || continue
  case "${w[0]##*/}" in
    rg | grep) continue ;;
    cd) dirs+=(-C "${w[1]:-.}") ;;
  esac

  for ((n = 0; n < ${#w[@]}; n++)); do
    tool="${w[n]##*/}"
    case "$tool" in
      codex-guard-canary) deny "canary" ;;
      git)
        case "$(subcommand $((n + 1)) "-C -c --git-dir --work-tree --namespace --config-env")" in
          merge | rebase | cherry-pick | revert | am | commit-tree | update-ref)
            deny "no history rewrites"
            ;;
          commit)
            # Local refs cannot prove that a commit has never been pushed.
            for ((k = n + 1; k < ${#w[@]}; k++)); do
              [[ ${w[k]} != --amend ]] || deny "no amends"
            done
            ;;
          push)
            # Require a named destination. With no refspec Git can choose
            # one from configuration, and HEAD alone follows the checkout
            # at execution time (possibly after a switch in this command).
            k=$((n + 1))
            repo=("${dirs[@]}")
            while [[ ${w[k]} != push ]]; do
              case "${w[k]}" in
                -C) k=$((k + 1)); repo+=(-C "${w[k]}") ;;
                -C*) repo+=(-C "${w[k]#-C}") ;;
              esac
              k=$((k + 1))
            done
            remote=""
            default=""
            destination=false
            for ((k = k + 1; k < ${#w[@]}; k++)); do
              case "${w[k]}" in
                -f* | -[^-]*f* | --force* | +*) deny "no force pushes" ;;
                --all | --mirror | --branches | --tags | --stdin | --prune | --delete | -d)
                  deny "name the destination branch explicitly"
                  ;;
                --repo=*) push_remote "${w[k]#--repo=}" ;;
                --repo) k=$((k + 1)); push_remote "${w[k]:-}" ;;
                -o | --push-option | --receive-pack | --exec) k=$((k + 1)) ;;
                -*) ;;
                *)
                  if [[ -z "$remote" ]]; then push_remote "${w[k]}"; continue; fi
                  branch="${w[k]##*:}"
                  branch="${branch#refs/heads/}"
                  case "$branch" in
                    '' | HEAD | *'$'* | *'*'* | *'?'* | *'['* | *']'* | *'{'* | *'}'*)
                      deny "use a literal named destination branch" ;;
                  esac
                  git check-ref-format "refs/heads/$branch" || deny "use a literal named destination branch"
                  if [[ "$branch" == "$default" || "$branch" == main || "$branch" == master ]]; then
                    deny "no pushes to the default branch"
                  fi
                  destination=true
                  ;;
              esac
            done
            [[ $destination == true ]] || deny "name the destination branch explicitly"
            ;;
        esac
        ;;
      just)
        case "$(subcommand $((n + 1)) "-f --justfile -d --working-directory --set --shell --dotenv-path --dotenv-filename --color")" in
          pr | ship) deny "no just pr or just ship" ;;
        esac
        ;;
      gh)
        group="$(subcommand $((n + 1)) "-R --repo")"
        case "$group" in
          pr | release)
            for ((k = n + 1; k < ${#w[@]}; k++)); do [[ ${w[k]} == "$group" ]] && break; done
            case "$group/$(subcommand $((k + 1)) "-R --repo")" in
              pr/create | pr/merge | pr/close | pr/reopen | pr/edit | pr/comment | pr/review | pr/ready | \
                release/create | release/delete | release/edit | release/upload)
                deny "no GitHub pull request or release writes"
                ;;
            esac
            ;;
          api)
            for ((k = n + 1; k < ${#w[@]}; k++)); do
              case "${w[k]}" in
                -f | -F | --field | --raw-field | --input) deny "no GitHub API writes" ;;
                -X | --method) [[ ${w[k + 1]:-GET} == [Gg][Ee][Tt] ]] || deny "no GitHub API writes" ;;
                --method=*) [[ ${w[k]#--method=} == [Gg][Ee][Tt] ]] || deny "no GitHub API writes" ;;
              esac
            done
            ;;
        esac
        ;;
      sst | alchemy)
        case "$(subcommand $((n + 1)) "--stage")" in deploy | remove | destroy) deny "no deploys" ;; esac
        ;;
      pulumi)
        case "$(subcommand $((n + 1)) "-s --stack -C --cwd")" in up | destroy) deny "no deploys" ;; esac
        ;;
      wrangler)
        case "$(subcommand $((n + 1)) "-c --config -e --env")" in deploy | publish) deny "no deploys" ;; esac
        ;;
      kubectl)
        case "$(subcommand $((n + 1)) "-n --namespace --context --kubeconfig --cluster --user -s --server")" in
          apply | delete | patch | edit | replace | scale | create) deny "no cluster changes" ;;
        esac
        ;;
      helm)
        case "$(subcommand $((n + 1)) "-n --namespace --kube-context --kubeconfig")" in
          install | upgrade | uninstall | rollback) deny "no cluster changes" ;;
        esac
        ;;
      flux)
        case "$(subcommand $((n + 1)) "-n --namespace --context --kubeconfig")" in
          reconcile | suspend | resume) deny "no cluster changes" ;;
        esac
        ;;
    esac
  done
done <<<"$segments"
exit 0
