"""Build gate for managed hooks; execute commands without a shell or user tools."""

import json
import os
from pathlib import Path
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import tomllib

from supervisor import permission_denial, stop_continuation


# The supervisor discards observer stdout and exits 0, so observers can only
# spend their timeout. Stop also admits the single Claude continuation handler.
FORBIDDEN_EVENTS = {"PreCompact"}
OBSERVE_ONLY_EVENTS = {"SubagentStop", "UserPromptSubmit"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def payload(event, command="ls", tool_name="Bash", tool_input=None):
    return json.dumps({
        "hook_event_name": event,
        "session_id": "hook-contract",
        "cwd": "/nonexistent/agent-hook-contract/cwd",
        "source": "startup",
        "tool_name": tool_name,
        "tool_input": {"command": command} if tool_input is None else tool_input,
    })


def has_control(value):
    if isinstance(value, dict):
        return ("decision" in value or value.get("continue") is False
                or value.get("permissionDecision") == "deny"
                or any(has_control(item) for item in value.values()))
    return isinstance(value, list) and any(has_control(item) for item in value)


def output_controls(hook, output):
    if not output.strip():
        return False
    if hook["kind"] == "observe":
        # Observers may print text. Inspect whole JSON and JSON lines, including
        # nested controls, so pretty-printing cannot conceal a blocking result.
        for text in [output, *output.splitlines()]:
            try:
                value = json.loads(text)
            except ValueError:
                continue
            require(not has_control(value), "observer emitted blocking/continuation control")
        return False
    if hook["kind"] == "continue":
        require(stop_continuation(output) is not None,
                "continue hook emitted something other than a Stop block")
        return True
    require(permission_denial(output) is not None,
            "deny hook emitted something other than PreToolUse permissionDecision deny")
    return True


def run(hook, text, environment, scratch, env_program, bare_path):
    command = [env_program, "-i", f"PATH={bare_path}", f"TMPDIR={scratch}"]
    command += [f"{key}={value}" for key, value in environment.items()]
    command += hook["argv"]
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, text=True, cwd=scratch,
                          start_new_session=True) as process:
        try:
            stdout, stderr = process.communicate(text, timeout=hook["timeout"])
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.communicate()
            raise ValueError("hook exceeded its declared timeout") from None
    require(process.returncode == 0, f"exit {process.returncode}: {stderr.strip()}")
    if hook.get("supervised"):
        require(len(stderr.encode("utf-8")) <= 241 and stderr.count("\n") <= 1,
                "supervisor stderr must be one short bounded line")
        if hook["kind"] == "observe":
            require(stdout == "", "supervised observer emitted stdout")
    return output_controls(hook, stdout)


def rendered_hooks(handlers, client):
    events = {}
    for hook in handlers:
        if hook["client"] == client:
            events.setdefault(hook["event"], []).append({
                "matcher": hook["matcher"],
                "hooks": [{"type": "command", "command": hook["command"], "timeout": hook["timeout"]}],
            })
    return events


def main():
    manifest, claude_file, codex_file, destination, env_program, bare_path = sys.argv[1:]
    handlers = json.loads(Path(manifest).read_text())
    require(sum(hook["kind"] == "continue" for hook in handlers) <= 1,
            "at most one continue (Stop) handler")
    for hook in handlers:
        event, kind = hook["event"], hook["kind"]
        require(event not in FORBIDDEN_EVENTS, f"forbidden event {event}")
        require(kind in {"observe", "deny", "continue"}, "unknown hook kind")
        require(event not in OBSERVE_ONLY_EVENTS or kind == "observe", f"{event} requires the observe kind")
        require(event != "Stop" or kind in {"observe", "continue"}, "Stop admits only observe or continue")
        require(kind != "deny" or event == "PreToolUse", "deny requires PreToolUse")
        require(kind != "continue" or event == "Stop", "continue requires Stop")
        require(kind != "continue" or hook["client"] == "claude", "continue is Claude-only")
        require(type(hook["timeout"]) is int and 0 < hook["timeout"] <= 15,
                "timeout must be explicit and between 1 and 15 seconds")
        require(hook["client"] in {"claude", "codex"}, "unknown hook client")
        require(isinstance(hook["argv"], list) and bool(hook["argv"])
                and all(isinstance(arg, str) for arg in hook["argv"])
                and shlex.split(hook["command"]) == hook["argv"], "hook command differs from argv")

    claude = json.loads(Path(claude_file).read_text())
    codex = tomllib.loads(Path(codex_file).read_text())
    require(isinstance(claude, dict) and claude.get("allowManagedHooksOnly") is True,
            "Claude managed settings must be an object with managed-only hooks")
    require(codex.get("allow_managed_hooks_only") is True, "Codex must use managed-only hooks")
    require(codex.get("features", {}).get("hooks") is True, "Codex managed hooks feature must be pinned on")
    for client, config in [("claude", claude), ("codex", codex)]:
        require(config["hooks"] == rendered_hooks(handlers, client), f"{client} hooks differ from declarations")

    with tempfile.TemporaryDirectory(prefix="agent-hook-contract-") as scratch:
        for hook in handlers:
            try:
                for environment in hook.get("environments", [{}]):
                    for text in ["{", "", "null", payload(hook["event"])]:
                        require(not run(hook, text, environment, scratch, env_program, bare_path),
                                "controlled a turn on malformed or harmless input")
                for probe in hook.get("probes", []):
                    # A probe is a typed command, or another tool's whole input
                    # (a file edit), named for the log by its `label`.
                    label = probe.get("command") or probe["label"]
                    text = payload(hook["event"], probe.get("command", "ls"),
                                   probe.get("tool_name", "Bash"), probe.get("tool_input"))
                    denied = run(hook, text, probe.get("environment", {}), scratch, env_program, bare_path)
                    require(denied == probe["deny"], f"wrong decision for {label!r}")
                    print(f"PASS {hook['name']}: {label!r}, {probe.get('environment', {})} -> {'deny' if denied else 'allow'}", flush=True)
            except (ValueError, OSError) as error:
                raise ValueError(f"{hook['name']}: {error}") from None
            print(f"PASS {hook['name']}: malformed/empty/null/harmless inputs and output controls", flush=True)

    output = Path(destination)
    output.mkdir()
    shutil.copyfile(claude_file, output / "managed-settings.json")
    shutil.copyfile(codex_file, output / "requirements.toml")
    print("PASS managed JSON/TOML match declarations; hook contract passed", flush=True)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError) as error:
        sys.exit(f"agent-hooks: {error}")
