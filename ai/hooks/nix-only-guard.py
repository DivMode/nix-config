#!/usr/bin/env python3
"""PreToolUse guard: block machine mutation that bypasses Nix.

Reads the hook payload on stdin, inspects the Bash command, and denies any
segment that changes macOS system/application state or installs software
outside the Nix/nix-darwin flow. Read-only inspection is always allowed.

The rule this enforces: desired state is declared in the Nix configuration and
applied by `darwin-rebuild switch`. Nothing else may touch the machine.
"""

import fnmatch
import collections
import json
import os
import re
import shlex
import signal
import subprocess
import sys

HOME = os.path.expanduser("~")

# Commands that are the sanctioned way to change the machine.
ALLOWED_PROGRAMS = {"darwin-rebuild", "nix", "nix-build", "nix-env", "nix-shell",
                    "nix-store", "nix-instantiate", "nix-collect-garbage",
                    "home-manager", "nixos-rebuild"}

# Wrappers to peel off before identifying the real program.
WRAPPERS = {"sudo", "env", "command", "exec", "nohup", "time", "doas"}
# Read-only subcommands agents may run, and only as `sudo -n /usr/bin/<tool>`:
# root through the NOPASSWD entry in modules/darwin/sudo.nix, and `-n` makes
# sudo fail rather than prompt. Subcommand names from `strings /usr/bin/sfltool`
# and profiles(1).
PRIVILEGED_READS = {
    "sfltool": {"dumpbtm", "dump", "list-info", "csinfo"},
    "profiles": {"show", "list", "status"},
}

PROTECTED_PATH_RE = re.compile(
    r"(?:^|[\s\"'=])(?:~|\$HOME|\$\{HOME\}|" + re.escape(HOME) + r")/"
    r"(?:Library|\.config)(?:/|\b)"
)

# iCloud Drive documents are the owner's files, not machine state: on
# 2026-12-26 a `cp` backup of a Stash profile in its iCloud folder was refused
# and the agent asked the owner to edit the profile by hand, and the owner
# ruled that agents edit these files themselves. A word naming a literal path
# inside a container (`~/Library/Mobile Documents/<container>/<entry>...`),
# alone or as a redirection target, may be written. Only plain filename
# characters count as literal: a word holding a variable, substitution, glob,
# zsh modifier such as `(:h)`, redirection or `..` could reach past the
# container, so it stays refused, as do the containers and their parent. A
# command naming such a document is then judged more strictly, not less:
# every other word that names ~/Library or ~/.config anywhere in it, after
# quote removal, refuses a write (review of #607).
ICLOUD_DOCUMENT_RE = re.compile(
    r"(?:[0-9&]?>{1,2}\|?)?(?:~|\$HOME|\$\{HOME\}|" + re.escape(HOME) + r")/"
    r"Library/Mobile Documents/([\w ~.,@%+=:'/-]*)")
PROTECTED_WORD_RE = re.compile(
    r"(?:~|\$HOME|\$\{HOME\}|" + re.escape(HOME) + r")/(?:Library|\.config)(?:/|\b)")


def icloud_document(word):
    """True when `word`, a redirection target included, names a literal path
    below a container folder of iCloud Drive."""
    match = ICLOUD_DOCUMENT_RE.fullmatch(word)
    if not match:
        return False
    parts = match.group(1).split("/")
    if ".." in parts:
        return False
    return len([p for p in parts if p not in ("", ".")]) >= 2


def words_beside_icloud_documents(raw):
    """The command's other words, after quote removal, when one of its words
    names an iCloud Drive document; None when none does or it cannot be
    split, and the ~/Library rules then judge the command as typed.

    No exemption, so the iCloud path is refused like the rest of ~/Library:
    - a segment ending in `>`, whose target split_segments cut off (it
      reads the `|` of `>|` and the `&` of `2>&1` as separators);
    - a carriage return, which shlex splits words on and the shell does not,
      so `"<document>"<CR>/../..` would read as two harmless words;
    - another word with a `..` step, which could climb out of a container
      from a directory or link inside it (`env -C <document> cp x ../..`,
      `ln -s ../../Preferences <document>`)."""
    if "\r" in raw or raw.rstrip().endswith(">"):
        return None
    try:
        words = shlex.split(raw)
    except ValueError:
        return None
    if not any(icloud_document(w) for w in words):
        return None
    beside = [w for w in words if not icloud_document(w)]
    if any(".." in re.split(r"[/=]", w) for w in beside):
        return None
    return beside

# Programs that write to whatever path they are given.
PATH_WRITERS = {"rm", "mv", "cp", "install", "mkdir", "touch", "tee", "ln",
                "chmod", "chown", "rsync", "truncate", "unlink", "rmdir"}

# macOS interface agents that launchd relaunches within a second and that hold
# no user work: restarting one only redraws the Dock, Finder windows, or the
# menu bar. The owner allowed these on 2026-10-06 so a refresh (a stale Dock
# icon) does not need them to type the command themselves. Applications and
# daemons stay blocked: their restarts belong in an activation entry that
# compares before and after.
SELF_RESTARTING_UI_AGENTS = {"Dock", "Finder", "SystemUIServer", "ControlCenter",
                             "TextInputMenuAgent"}


def restarts_only_ui_agents(args):
    """True for `killall [-q] [-u USER] NAME...` where every NAME is one of
    SELF_RESTARTING_UI_AGENTS. Any other flag — a signal, -m pattern matching,
    -c, -t — or any other name keeps the command blocked."""
    names = []
    i = 0
    while i < len(args):
        arg = args[i]
        if arg == "-q":
            i += 1
        elif arg == "-u" and i + 1 < len(args):
            i += 2
        elif arg.startswith("-"):
            return False
        else:
            names.append(arg)
            i += 1
    return bool(names) and all(name in SELF_RESTARTING_UI_AGENTS for name in names)


# uv is the only owner of Python (global policy). Its interpreters refuse pip
# installs (EXTERNALLY-MANAGED); these are the agent commands that install into
# an interpreter anyway, or defeat that refusal, as a project recipe's
# `pip3 install --break-system-packages` did on 2026-10-06.
PIP_PROGRAM_RE = re.compile(r"pip(?:3(?:\.\d+)?)?")
PYTHON_PROGRAM_RE = re.compile(r"python(?:3(?:\.\d+)?)?")


def installs_python_packages_outside_uv(prog, args, raw):
    if PYTHON_PROGRAM_RE.fullmatch(prog):
        if "-m" not in args or args[args.index("-m") + 1:args.index("-m") + 2] != ["pip"]:
            return False
        args = args[args.index("-m") + 2:]
    elif not PIP_PROGRAM_RE.fullmatch(prog) and prog != "uv":
        return False
    if "--break-system-packages" in args or "PIP_BREAK_SYSTEM_PACKAGES" in raw:
        return True
    flagless = [a for a in args if not a.startswith("-")]
    if prog == "uv":
        return flagless[:2] == ["pip", "install"] and "--system" in args
    return flagless[:1] == ["install"]


# The supervisor forwards a denial in one atomic pipe write and drops one
# larger than PIPE_BUF (supervisor.py, emit(); 512 bytes on macOS), and a
# dropped denial lets the command run. The build contract showed it on
# 2026-11-11: a 560-byte reason for `kill -TERM -- "-$group"` was never
# delivered. A long reason therefore loses its middle: the start names the
# command, the end says what to do instead.
DENIAL_LIMIT = 500
DENIAL_HEAD = 120


def denial(reason):
    """The hook output for a denial, as the supervisor re-serialises it."""
    def encoded(text):
        return json.dumps({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": text,
            }
        }, separators=(",", ":"))

    # Cut first to a size the loop below finishes quickly: re-encoding a long
    # reason twenty characters at a time took 27 seconds for a 960 KB line
    # (a thirteenth-pass finding), past the client's ten.
    if len(reason) > 2 * DENIAL_LIMIT:
        reason = reason[:DENIAL_HEAD] + " [...] " + reason[-(2 * DENIAL_LIMIT - DENIAL_HEAD):]
    output, cut = encoded(reason), 0
    while len(output) > DENIAL_LIMIT and DENIAL_HEAD + cut < len(reason):
        cut += 20
        output = encoded(reason[:DENIAL_HEAD] + " [...] " + reason[DENIAL_HEAD + cut:])
    if len(output) > DENIAL_LIMIT:
        # The start alone is too long once escaped (non-ASCII text costs six
        # bytes a character). A denial with a bare reason still denies.
        output = encoded("Blocked by the machine's command guard (the reason was too long to send).")
    return output


def deny(reason):
    print(denial(reason))
    sys.exit(0)


# A heredoc introducer: <<EOF, <<-EOF, <<'EOF', << "EOF".
HEREDOC_RE = re.compile(r"<<-?\s*(['\"]?)([A-Za-z_][A-Za-z0-9_]*)\1")

# Interpreters that EXECUTE a heredoc body instead of consuming it as data.
SHELL_INTERPRETERS = {"bash", "sh", "zsh", "dash", "ksh", "fish", "csh", "tcsh"}


def strip_heredoc_bodies(command):
    """Remove heredoc bodies that are DATA, so they are not read as commands.

    This is the guard's single largest source of false positives, and every
    instance looks the same: text that merely NAMES a blocked mechanism gets
    sliced up by split_segments() and checked as though it were being run.

    Two things routinely carry such text, and neither changes the machine:

      - `git commit -F -` heredocs. A commit message explaining why a rule
        exists has to name the thing it forbids. Twice already, a commit
        describing this very guard was blocked by it.
      - `python3 - <<'PY' ... PY` heredocs that WRITE a Nix module. Declaring
        a machine change in the repository is what the guard's own denial
        message instructs you to do, so blocking it told the author to do the
        one thing it then refused to let them do.

    Bodies fed to a shell are deliberately NOT stripped. `bash <<'EOF'` really
    does execute what it contains, so that text is a command and must stay
    checked. The distinction is effect, not spelling.
    """
    lines = command.split("\n")
    kept = []
    index = 0
    while index < len(lines):
        line = lines[index]
        kept.append(line)
        index += 1

        terminators = [match.group(2) for match in HEREDOC_RE.finditer(line)]
        if not terminators:
            continue

        # If this line hands the body to a shell, the body is executable and
        # every line of it stays in scope for checking.
        words = re.findall(r"[A-Za-z0-9_./-]+", line)
        if any(os.path.basename(word) in SHELL_INTERPRETERS for word in words):
            continue

        for terminator in terminators:
            while index < len(lines) and lines[index].strip() != terminator:
                index += 1
            if index < len(lines):
                index += 1  # drop the terminator line itself
    return "\n".join(kept)


def split_segments(command):
    """Split a compound command into individually-checkable segments."""
    command = strip_heredoc_bodies(command)
    return [s for s in re.split(r"&&|\|\||[;&|\n]", command) if s.strip()]


# The owner's credentials are not the repository's. On 2026-09-14 an agent hit
# the 1Password service account's quota and "worked around" it by unsetting the
# token so `op` fell back to the signed-in desktop session, which raised an
# authorisation dialog on the owner's screen for every process. These rules
# deny that class of command before it runs: invoking the `op` CLI at all,
# unsetting or overriding an OP_* variable, and reading ~/.config/op. Secrets
# reach a repository only through its own loader (Connect); a failure there is
# a stop, never a search for another credential.
OP_VARIABLE_RE = re.compile(
    r"(?:^|[\s;&|(])(?:env\s+(?:-\S+\s+)*-u\s+OP_|unset\s+(?:-\S+\s+)*OP_|"
    r"(?:export\s+)?OP_(?:SERVICE_ACCOUNT_TOKEN|CONNECT_HOST|CONNECT_TOKEN|SESSION_[A-Za-z0-9_]+)=)"
)

# Agent shells run with OP_BIOMETRIC_UNLOCK_ENABLED=false so that no command,
# typed or buried in a script, can reach the 1Password desktop app and raise a
# Touch ID prompt (2026-10-31). Setting it, unsetting it, or starting from an
# empty environment (`env -i`) all hand a buried `op` call the app again. Judged
# on the parsed words of the segment, so quoting cannot hide an assignment and
# a command that only prints or searches the text (echo, grep) is not denied.
BIOMETRIC = "OP_BIOMETRIC_UNLOCK_ENABLED"
DECLARERS = {"export", "declare", "typeset", "local", "readonly"}


def reenables_app_integration(tokens):
    """True when this segment's words would set, unset or drop BIOMETRIC."""
    i = 0
    while i < len(tokens):
        word = tokens[i]
        if word.startswith(BIOMETRIC + "="):
            return True  # a leading assignment, before any program
        if re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", word):
            i += 1
            continue
        head = os.path.basename(word)
        rest = tokens[i + 1:]
        if head == "unset":
            return BIOMETRIC in rest
        if head in DECLARERS:
            return any(arg == BIOMETRIC or arg.startswith(BIOMETRIC + "=") for arg in rest)
        if head == "env":
            j = 0
            while j < len(rest):
                arg = rest[j]
                if arg in {"-i", "--ignore-environment", "-"}:
                    return True
                if arg in {"-u", "--unset"}:
                    if j + 1 < len(rest) and rest[j + 1] == BIOMETRIC:
                        return True
                    j += 2
                    continue
                if arg in {f"-u{BIOMETRIC}", f"--unset={BIOMETRIC}"} or arg.startswith(BIOMETRIC + "="):
                    return True
                if arg.startswith("-") or re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", arg):
                    j += 1
                    continue
                break
            i += 1 + j
            continue
        if head in WRAPPERS:
            i += 1
            while i < len(tokens) and tokens[i].startswith("-"):
                i += 1
            continue
        return False
    return False
OP_CONFIG_RE = re.compile(
    r"(?:~|\$HOME|\$\{HOME\}|" + re.escape(HOME) + r")/\.config/op(?:/|\b)"
)


def credential_boundary(raw, prog):
    """Deny commands that reach past the repository's secrets loader."""
    if prog == "op":
        # Typed 1Password administration used to be allowed here. Agent shells
        # now run with the desktop app integration off, so it could only fail;
        # each owner-approved step has a declared command instead.
        return ("Blocked: the 1Password CLI (`op`) is never invoked from an agent command. "
                "Secrets come only through the repository's own loader (Connect). "
                "Administration has declared commands: `nix-config-connect-item put` to store "
                "or edit an item, and `nix-config-op-admin vault create NAME`, `nix-config-op-admin "
                "item move ITEM --current-vault A --destination-vault B` and `nix-config-op-admin "
                "vault user grant ...` (a vault it created), none of which prompts. Only these ask "
                "for the owner's Touch ID: `nix-config-connect-rotate --add-vault VAULT` (Connect "
                "access), `nix-config-op-owner vault user grant ...` (any other vault), "
                "`nix-config-op-owner connect token delete ...` and the one-time "
                "`nix-config-op-admin setup`. "
                "If one fails, stop and report; do not find another credential.")
    if OP_VARIABLE_RE.search(raw):
        return ("Blocked: unsetting or overriding an OP_* variable. The repository's secrets "
                "loader owns 1Password access; nothing may strip its token or point it "
                "at another session.")
    if OP_CONFIG_RE.search(raw):
        return ("Blocked: ~/.config/op holds the owner's 1Password credentials. Agents do "
                "not read or write it; the repository's loader reads what it needs itself.")
    return None


# Writes to GitHub go through gh, which this configuration wraps so that text
# naming a private project never posts to the public repository
# (scripts/gh-private-names-guard.sh, 2026-10-09). An agent keeps its token, so
# it could still post with its own HTTP request; these rules deny the obvious
# shapes of that in Claude Code. They match command text, so a client written
# to evade them is not stopped — the residual the wrapper's commit names.
GITHUB_API_RE = re.compile(r"(?:api|uploads)\.github\.com|github\.com/api/", re.I)
HTTP_CLIENTS = {"curl", "wget", "http", "https", "httpie", "xh", "xhs"}
WRITE_METHODS = {"POST", "PUT", "PATCH", "DELETE"}
INTERPRETERS_RE = re.compile(r"(?:python[0-9.]*|node|nodejs|deno|bun|ruby|perl|php)")
SCRIPT_WRITE_RE = re.compile(r"\b(?:post|put|patch|delete)\b|method\s*[:=]", re.I)
RAW_GITHUB_WRITE = ("Blocked: a write to the GitHub API outside gh. Use `gh` (`gh api` for "
                    "anything without a subcommand): it is wrapped to refuse private project "
                    "names in text posted to the public repository, and a raw request skips that.")


def raw_github_write(prog, args, raw):
    """True for an HTTP client sending a write to the GitHub API."""
    if prog not in HTTP_CLIENTS or not GITHUB_API_RE.search(raw):
        return False
    if prog == "curl":
        for i, arg in enumerate(args):
            if arg in ("-X", "--request") and i + 1 < len(args):
                if args[i + 1].upper() != "GET":
                    return True
            elif arg.startswith("-X") and len(arg) > 2 and arg[2:].upper() != "GET":
                return True
            elif arg.startswith(("--data", "--json", "--form", "--upload-file")) or \
                    arg in ("-d", "-F", "-T") or (arg[:2] in ("-d", "-F", "-T") and len(arg) > 2):
                return True
        return False
    if prog == "wget":
        return any(a.startswith(("--post-data", "--post-file", "--body-data", "--body-file", "--method"))
                   for a in args)
    # httpie and xh: an explicit write method, or any request item that sends
    # data (field=value, field:=json, field@file) — not a query (name==value)
    # or a header (Name:value).
    positional = [a for a in args if not a.startswith("-")]
    if positional and positional[0].upper() in WRITE_METHODS:
        return True
    return any(re.match(r"[^=:@\s]+(?::=|=(?!=)|@)", a) for a in positional[1:])


# Never rerun hoping for green (owner, 2026-12-19): one repository's database
# lanes timed out for a week while a dozen sessions reran them by hand
# instead of fixing the cause. A rerun goes through the repository's own
# command, which refuses one when a test failed or timed out. A raw HTTP
# request to the same endpoints is a write outside gh, refused above. A run
# or job URL can come from a variable. Match the final path component even
# when the prefix is unknown. A ? or # starts a query or fragment only
# outside braces (e.g. ${run_url:?} and ${run_url#https://example.org}).
RERUN_ENDPOINT_RE = re.compile(r"^(?:[^?#{}]|\{[^}]*\})*/rerun(?:-failed-jobs)?/?(?:[?#]|$)")
RERUN_DENIAL = ("Blocked: rerunning a GitHub Actions run or job by hand. Never rerun hoping for "
                "green: a failed or timed-out test is a defect to fix. Use the repository's own "
                "rerun command (`pr:land --rerun` where it exists), which reruns only when the "
                "runner or network died before the tests ran.")


# gh's options that take a value, global and `gh api`'s, so that a value such
# as `--jq` or `-f body=…` is never read as the subcommand or the endpoint.
GH_VALUE_FLAGS = {"-R", "--repo", "--hostname", "-F", "--field", "-f", "--raw-field", "-H",
                  "--header", "-X", "--method", "-q", "--jq", "-t", "--template", "-p",
                  "--preview", "--cache", "--input"}


def rerun_verdict(commands):
    """RERUN_DENIAL for `gh run rerun` or `gh api <rerun endpoint>` anywhere in
    the command: after `do` or `then`, behind `xargs`, inside `bash -c`."""
    for record in commands:
        prog, *args = record["argv"]
        if os.path.basename(prog) != "gh":
            continue
        words = positionals(args, GH_VALUE_FLAGS)
        if words[:2] == ["run", "rerun"] or (words[:1] == ["api"] and len(words) > 1
                                             and RERUN_ENDPOINT_RE.search(words[1])):
            return RERUN_DENIAL
    return None


# An unquoted heredoc body is expanded by the shell before it is written:
# every `...` and $(...) in it runs as a command. On 2026-10-09 a project
# session wrote a prompt file with `cat > prompt.md <<EOF`, and the Markdown
# code spans in its body ran a test suite, hit a zsh glob error, and left the
# prompt silently garbled. Quoting the delimiter keeps the body literal.
HEREDOC_SUBSTITUTION = ("Blocked: this heredoc's delimiter is unquoted, so the shell runs every "
                        "backtick span and `$(...)` in its body while writing it. Quote the "
                        "delimiter (`<<'EOF'`) so the body stays literal, or write the file with "
                        "the Write tool; to insert a command's output, set a variable first and "
                        "expand `$VAR`.")
HEREDOC_WORD_END = set(" \t\n;&|<>()")
SUBSTITUTION_RE = re.compile(r"`|\$\((?!\()")  # $(( )) is arithmetic, not a command


def heredoc_word(command, i):
    """Read the heredoc word at i: (delimiter after quote removal, quoted, end).
    Any quoting in the word — 'EOF', "EOF", \\EOF — makes the body literal."""
    word, quoted = [], False
    while i < len(command) and command[i] not in HEREDOC_WORD_END:
        if command[i] == "\\":
            word.append(command[i + 1:i + 2])
            quoted, i = True, i + 2
        elif command[i] in "'\"":
            close = command.find(command[i], i + 1)
            close = len(command) if close == -1 else close
            word.append(command[i + 1:close])
            quoted, i = True, close + 1
        else:
            word.append(command[i])
            i += 1
    return "".join(word), quoted, i


def unquoted_heredoc_substitution(command):
    """True when an unquoted heredoc's body contains a backtick or `$(`."""
    return any(SUBSTITUTION_RE.search(body) for body in unquoted_heredoc_bodies(command))


def substitutions(body):
    """The command text inside each `$(...)` and backtick pair of a heredoc
    body. Quotes do not quote there, so the body is not walked as shell."""
    i, n = 0, len(body)
    while i < n:
        if body.startswith("$((", i):
            close = body.find("))", i)
            i = n if close == -1 else close + 2
        elif body.startswith("$(", i):
            depth, j = 1, i + 2
            while j < n and depth:
                depth += (body[j] == "(") - (body[j] == ")")
                j += 1
            yield body[i + 2:j - 1 if depth == 0 else n]
            i = j
        elif body[i] == "`":
            close = body.find("`", i + 1)
            close = n if close == -1 else close
            yield body[i + 1:close]
            i = close + 1
        else:
            i += 1


def unquoted_heredoc_bodies(command):
    """The body of each unquoted heredoc, where the shell runs substitutions.

    HEREDOC_RE reads lines without quote context, which would take a `<<EOF`
    that is only named inside a quoted --body or -m string for a real heredoc.
    So this walks the command the way the shell tokenises it: quoted strings,
    $( ... ) nesting (where quoting starts afresh, as in "$(cat <<'EOF' ...)"),
    arithmetic (( )) where << is a shift, and comments. Each pending heredoc's
    body is the lines after the next unquoted newline, up to the line equal to
    its delimiter (leading tabs stripped for <<-)."""
    stack = []  # open contexts: '"' string, '(' $( or subshell, '((' arithmetic
    pending = []
    i, n = 0, len(command)
    while i < n:
        c = command[i]
        if c == "\\":
            i += 2
            continue
        if stack and stack[-1] == '"':
            if c == '"':
                stack.pop()
            elif command.startswith("$(", i):
                stack.append("(")
                i += 1
            i += 1
            continue
        if c == "'":
            close = command.find("'", i + 1)
            i = n if close == -1 else close + 1
            continue
        if c == '"':
            stack.append('"')
        elif command.startswith("((", i):
            stack.append("((")
            i += 1
        elif c == "(":
            stack.append("(")
        elif c == ")" and stack:
            if stack.pop() == "((":
                i += 1  # the second ) of ))
        elif c == "#" and (i == 0 or command[i - 1] in " \t\n;&|("):
            close = command.find("\n", i)
            i = n if close == -1 else close
            continue
        elif command.startswith("<<<", i):
            i += 3
            continue
        elif command.startswith("<<", i) and "((" not in stack:
            i += 2
            strip_tabs = command.startswith("-", i)
            i += strip_tabs
            while i < n and command[i] in " \t":
                i += 1
            delimiter, quoted, i = heredoc_word(command, i)
            if delimiter:
                pending.append((delimiter, strip_tabs, quoted))
            continue
        elif c == "\n" and pending:
            i += 1
            for delimiter, strip_tabs, quoted in pending:
                body = []
                while i < n:
                    end = command.find("\n", i)
                    end = n if end == -1 else end
                    line = command[i:end]
                    i = end + 1
                    if (line.lstrip("\t") if strip_tabs else line) == delimiter:
                        break
                    body.append(line)
                # \\, \` and \$ are literal in an unquoted body.
                if not quoted:
                    yield re.sub(r"\\[\\`$]", "", "\n".join(body))
            pending = []
            continue
        i += 1


# Claude Code cannot statically check a script handed to a shell as a string,
# so it stops for approval even in bypass mode ("This shell -c script runs rm
# and could not be checked": a sub-agent's echo-only `/bin/bash -c '…'`
# prompted the owner on 2026-10-09). The rule held only as prose until an
# agent ran `gtimeout 5400 bash -c 'until …; do sleep 20; done'` (#187).
# It judges the executable position, not the text: a grep, a quoted message
# or a data heredoc that names `bash -c` changes nothing and must pass.
STRING_EXECUTION = ("Blocked: a script string run through `sh -c`, `bash -c`, `zsh -c` or `eval`. "
                    "Claude Code cannot check such a script and asks the owner to approve it. "
                    "Write the script to the session scratchpad and run it with `bash <file>`.")
ASSIGNMENT_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_]*=")
# Reserved words after which the next word is still a command.
SHELL_KEYWORDS = {"if", "then", "else", "elif", "while", "until", "do", "!", "{"}
# Programs that run the program named after them, with their flags that take
# a separate argument. timeout and gtimeout also take a duration first.
COMMAND_WRAPPERS = {
    "env": {"-u", "--unset", "-C", "--chdir", "-P"},
    "sudo": {"-u", "--user", "-g", "--group", "-h", "--host", "-p", "--prompt", "-C", "-D", "--chdir"},
    "doas": {"-u", "-C"},
    "nice": {"-n", "--adjustment"},
    "timeout": {"-k", "--kill-after", "-s", "--signal"},
    "gtimeout": {"-k", "--kill-after", "-s", "--signal"},
    "xargs": {"-I", "-J", "-L", "-n", "-P", "-s", "-E", "-R", "-S", "-d", "-a"},
    "nohup": set(), "command": set(), "exec": {"-a"}, "time": set(),
}
# The two names of the memory queue's runner (cpu-lock is an alias for
# `membrake exec`).
QUEUE_RUNNERS = {"cpu-lock", "membrake"}
SHELL_C_FLAG_RE = re.compile(r"-[A-Za-z]*c[A-Za-z]*")  # -c, -lc, -ec


def strip_runner(tokens):
    """The command a leading runner executes, or None when there is no runner.

    check() judges the program at the head of a segment, so a runner in front
    hid it: `gtimeout 60 rm -r ~/Library/x` and `cpu-lock run … -- mkdir
    ~/Library/x` were both allowed, and cpu-lock is the wrapper the global
    policy requires for heavy work (measured 2026-10-31). `membrake exec … --
    cmd` is the same runner, and cpu-lock is now an alias for it."""
    if not tokens:
        return None
    head = os.path.basename(tokens[0])
    if head in ("timeout", "gtimeout", "nice"):
        i = 1
        while i < len(tokens) and tokens[i].startswith("-"):
            i += 1 + (tokens[i] in COMMAND_WRAPPERS[head])
        return tokens[i + (head != "nice"):]  # timeout's duration is not the program
    if head == "cpu-lock" or (head == "membrake" and tokens[1:2] == ["exec"]):
        return tokens[tokens.index("--") + 1:] if "--" in tokens else []
    return None


def peel(tokens):
    """One layer off a command: (what it runs, whether the layer was the memory
    queue), or None when `tokens` already start with the program.

    A layer is a runner (see strip_runner), a wrapper such as `sudo` or `env`
    with its own flags (`env -u NAME`, `env -i`, `sudo -E` are not the program;
    nor is the argument of the flags that take one), or a leading VAR=value."""
    head = os.path.basename(tokens[0])
    inner = strip_runner(tokens)
    if inner is not None:
        return inner, head in QUEUE_RUNNERS
    if head in WRAPPERS or ASSIGNMENT_RE.match(tokens[0]):
        tokens = tokens[1:]
        while tokens and tokens[0].startswith("-"):
            flag = tokens.pop(0)
            if flag in {"-u", "--unset", "-C", "--chdir", "-S", "--split-string",
                        "-p", "--prompt", "-g", "--group", "-h", "--host"} and tokens:
                tokens.pop(0)
        return tokens, False
    return None


# Script strings inside script strings (`eval eval …`, `sh -c "sh -c …"`) are
# walked to this depth. Deeper text is not judged in part: the command is
# refused (see command_verdict), because a hook that crashes lets it run.
STRING_MAX_NESTING = 8
TOO_DEEP = ("Blocked: this command nests script strings (`eval`, `sh -c`) too deeply for the "
            "command guard to read. Write the commands out, or put them in a script file.")


class TooDeep(Exception):
    """Script strings nested deeper than STRING_MAX_NESTING."""


def runs_script_string(command, scripts=None, commands=None, nesting=0, bounded=False):
    """True when `sh|bash|zsh -c` or `eval` is in an executable position.

    Walks the command the way the shell tokenises it: quoting, `\\` escapes,
    comments, `$(`, backticks and `(` (each opening a fresh command, including
    inside double quotes, where they still run), redirections and their
    operands, and the separators `;` `&` `|` and newline. Each word is judged
    by where it stands: after a separator, keyword, assignment, or wrapper
    such as `gtimeout 60` or `membrake exec … --`, it is the program; anything
    else is an argument.

    When `scripts` is a list, every file this command would execute as shell
    is appended to it: the file a shell is given (`bash file`, `zsh -li file`),
    the file `source` or `.` reads, and a program named by path (`./run.sh`),
    which script_verdict() opens only if it has a shell shebang.

    When `commands` is a list, every other simple command is appended to it
    as {"argv": [program name, argument, ...], "lookup": bool, "direct":
    bool}, wherever it stands (after `do`, inside `$(...)`, behind `xargs`).
    `lookup` is true when its targets come from a process search: a
    PROCESS_LOOKUPS program earlier in the same pipeline, or inside a
    substitution among its arguments. `direct` is true when the program is
    the bare word the shell resolves itself, with no path and no wrapper or
    runner in front. An argument that is only a substitution leaves no word."""
    if nesting > STRING_MAX_NESTING:
        raise TooDeep
    command = strip_heredoc_bodies(command)
    mode, skip, wrapper, duration = "cmd", 0, None, False
    stack = []  # open '"', or '(' / '`' with the outer word and state saved
    word, started = [], False
    found = False  # a script string, when collecting scripts past it
    current, fed = None, False  # the command being collected; a lookup feeds this pipeline
    # Loops and groups a lookup feeds, still open: `pgrep … | while read p;
    # do kill "$p"; done` and `for p in $(pgrep …); do kill "$p"; done` feed
    # every command up to the matching `done`, `fi`, `}` or `esac`.
    fed_blocks = 0
    loop = None  # the `for` or `select` whose word list is being read
    wait_loops = []  # while/until condition (False), body (True), or for/select (None)
    timed = bounded  # the whole text runs under an outer timeout
    wrapped = False  # a wrapper or runner stands in front of the program
    code, code_words = None, []  # shell text follows: "one" word (`sh -c`) or "all" (`eval`)
    cases = 0  # `case` statements open in this context, whose patterns end in `)`
    lead = []  # the words before the program of this simple command (`sudo -n`)

    def flush():
        # `eval`'s arguments are one command once joined.
        nonlocal code_words
        if code_words:
            words, code_words = code_words, []
            runs_script_string(" ".join(words), scripts, commands, nesting + 1, timed)

    def restart():
        # A new command begins.
        nonlocal mode, skip, wrapper, duration, current, wrapped, code, timed, lead
        flush()
        mode, skip, wrapper, duration = "cmd", 0, None, False
        lead = []
        current, wrapped, code = None, False, None
        timed = bounded

    def begin(name, direct):
        nonlocal current, fed, loop
        current = {"argv": [name], "lookup": fed, "direct": direct,
                   "lead": lead[:-1], "program": lead[-1] if lead else name}
        if timed:
            current["timed"] = True
        if name in ("sleep", "gsleep") and True in wait_loops and not bounded:
            current["polling"] = True
        if name in ("for", "select"):
            loop = current
        if commands is not None:
            commands.append(current)
        if name in PROCESS_LOOKUPS:
            fed = True
            for entry in stack:
                if len(entry) > 1 and entry[7] is not None:
                    entry[7]["lookup"] = True

    def hit(follows):
        # Typed, the first hit decides. Collecting, keep walking: a file's
        # later lines can still run other scripts, and the script string
        # itself is walked for the commands it holds.
        nonlocal found, mode, code
        found, mode, code = True, "arg", follows
        return scripts is None

    def judge(text, quoted=False):
        nonlocal mode, skip, wrapper, duration, current, wrapped, code, cases, fed, fed_blocks, loop, timed
        if current is None:
            lead.append(text)
        if skip:
            skip -= 1
        elif mode == "dashdash":
            if text == "--":
                mode = "cmd"  # cpu-lock and membrake exec run what follows their `--`
        elif mode == "shell":
            if text in ("-o", "+o", "-O", "+O"):
                skip = 1
            elif SHELL_C_FLAG_RE.fullmatch(text):
                return hit("one")
            elif not text.startswith(("-", "+")):
                mode = "arg"  # the script file: `bash script.sh`
                if scripts is not None:
                    scripts.append((text, "shell"))
        elif mode == "wrapper" and text.startswith("-"):
            if wrapper == "command" and text in ("-v", "-V"):
                mode = "arg"  # `command -v NAME` asks what NAME is; it runs nothing
            else:
                skip = int(text in COMMAND_WRAPPERS[wrapper])
        elif mode == "wrapper" and duration:
            duration = False
            timed = True
        elif mode in ("cmd", "wrapper"):
            name = os.path.basename(text)
            if mode == "cmd" and not quoted:
                if text in ("while", "until", "for", "select"):
                    wait_loops.append(None if text in ("for", "select") else False)
                elif text == "do" and wait_loops and wait_loops[-1] is False:
                    wait_loops[-1] = True
                elif text == "done" and wait_loops:
                    wait_loops.pop()
                if text == "do" and loop is not None:
                    if loop["lookup"] and not fed:
                        fed, fed_blocks = True, fed_blocks + 1
                    loop = None
                elif fed and text in ("while", "until", "if", "{", "for", "select", "case"):
                    fed_blocks += 1
                elif fed_blocks and text in ("done", "fi", "}", "esac"):
                    fed_blocks -= 1
            if ASSIGNMENT_RE.match(text) or (mode == "cmd" and text in SHELL_KEYWORDS):
                pass
            elif mode == "cmd" and text == "esac" and not quoted:
                cases = max(0, cases - 1)
            elif name == "eval":
                return hit("all")
            elif name in COMMAND_WRAPPERS:
                mode, wrapper, duration = "wrapper", name, name in ("timeout", "gtimeout")
                wrapped = True
            elif name in QUEUE_RUNNERS:
                mode, wrapped = "dashdash", True
            elif name in SHELL_INTERPRETERS or name in ("source", "."):
                mode = "shell"
            else:
                mode = "arg"
                if scripts is not None and "/" in text:
                    scripts.append((text, "program"))
                begin(name, not wrapped and text == name)
                if text == "case":
                    cases += 1
        elif mode == "arg" and code == "one":
            # `sh -c -- TEXT`: the option terminator is not the text.
            if text != "--":
                code = None
                if scripts is not None:
                    runs_script_string(text, scripts, commands, nesting + 1, timed)
        elif mode == "arg" and code == "all":
            # `eval -- TEXT`: likewise.
            if code_words or text != "--":
                code_words.append(text)
        elif mode == "arg" and text == "{" and not quoted:
            # `name() { command` and `function name { command`: the brace
            # opens a body, so the next word is a program again. A quoted
            # brace is an argument.
            mode, current, wrapped = "cmd", None, False
        elif mode == "arg" and current is not None:
            current["argv"].append(text)
        return False

    def finish():
        nonlocal word, started
        text, had, quoted = "".join(word), started or bool(word), started
        word, started = [], False
        return had and judge(text, quoted)

    def in_case_pattern(after_blank=False):
        # The word before this `)` is a `case` pattern: at a command's start
        # inside a `case`, or among the words of `case WORD in`. With
        # `after_blank` (a top-level `)` that follows a blank, never one that
        # closes a substitution) also a single word a blank already ended and
        # so took for a command name: `'esac' )`.
        return cases and (mode == "cmd" or (current is not None and (
            (current["argv"][0] == "case" and "in" in current["argv"])
            or (after_blank and mode == "arg" and len(current["argv"]) == 1))))

    def drop_pattern():
        # A pattern ended by a blank was recorded as a command; it is not one.
        if (current is not None and len(current["argv"]) == 1 and commands
                and commands[-1] is current):
            commands.pop()

    def open_command(context, piped=False):
        nonlocal mode, skip, wrapper, duration, word, started, current, fed, wrapped, code, cases
        nonlocal fed_blocks, loop, wait_loops, timed, lead
        stack.append((context, word, started, mode, skip, wrapper, duration, current, fed, wrapped,
                      code, cases, code_words[:], fed_blocks, loop, wait_loops, timed, lead))
        lead = []
        fed_blocks, loop = 0, None
        wait_loops, timed = wait_loops[:], bounded
        del code_words[:]
        word, started = [], False
        mode, skip, wrapper, duration = "cmd", 0, None, False
        current, wrapped, code, cases = None, False, None, 0
        # A pipeline's lookup feeds a subshell (`pgrep … | (xargs kill)`),
        # not a substitution, which reads nothing from the pipe.
        fed = fed and piped

    def close_command():
        nonlocal mode, skip, wrapper, duration, word, started, current, fed, wrapped, code, cases
        nonlocal fed_blocks, loop, wait_loops, timed, lead
        hit = finish()
        flush()
        (_, word, started, mode, skip, wrapper, duration, current, fed, wrapped,
         code, cases, saved_words, fed_blocks, loop, wait_loops, timed, lead) = stack.pop()
        code_words.extend(saved_words)
        if in_case_pattern():
            restart()  # `case WORD in (PATTERN) command`: the group was the pattern
        elif skip or mode == "arg":
            # A substitution that adds no text is still the word it stands
            # for: a redirection's operand (`>$(mktemp) NAME` must not take
            # NAME for the operand) or an argument.
            started = True
        return hit

    i, n = 0, len(command)
    while i < n:
        c = command[i]
        if stack and stack[-1][0] == '"':
            if c == "\\":
                word.append(command[i + 1:i + 2])
                i += 2
                continue
            if c == '"':
                stack.pop()
            elif command.startswith("$((", i):
                close = command.find("))", i)
                i = n if close == -1 else close + 2
                continue
            elif command.startswith("$(", i):
                open_command("(")
                i += 1
            elif c == "`":
                open_command("`")
            else:
                word.append(c)
            i += 1
            continue
        if c == "\\":
            if command[i + 1:i + 2] != "\n":
                # An escaped character quotes the word, as `'…'` does: `\esac`
                # and `\{` are not reserved words.
                word.append(command[i + 1:i + 2])
                started = True
            i += 2
            continue
        if c == "'":
            close = command.find("'", i + 1)
            close = n if close == -1 else close
            word.append(command[i + 1:close])
            started, i = True, close + 1
            continue
        if c == '"':
            stack.append(('"',))
            started = True
        elif c in " \t":
            if finish():
                return True
        elif c == "#" and not word and not started:
            close = command.find("\n", i)
            i = n if close == -1 else close
            continue
        elif command.startswith("$((", i):
            close = command.find("))", i)
            i = n if close == -1 else close + 2
            continue
        elif command.startswith("$(", i):
            open_command("(")
            i += 1
        elif c == "`":
            if stack and stack[-1][0] == "`":
                if close_command():
                    return True
            else:
                open_command("`")
        elif c == "(":
            if finish():
                return True
            open_command("(", piped=True)
        elif c == ")":
            if mode == "cmd" and "".join(word) == "esac" and not started:
                # `$(case … esac)`: the word ends the case, and this `)` is
                # the substitution's.
                if finish():
                    return True
            if in_case_pattern(after_blank=not word and not started and command[i - 1:i] in (" ", "\t")):
                # `PATTERN)`: what follows is the arm's command, also inside
                # a substitution, whose own `)` this is not.
                word, started = [], False
                drop_pattern()
                restart()
            elif stack and stack[-1][0] == "(":
                if close_command():
                    return True
            elif finish():
                return True
            else:
                restart()  # a `)` that closes nothing: read on as a command
        elif c in "<>" or (c == "&" and command.startswith(">", i + 1)):
            if finish():
                return True
            while i < n and command[i] in "<>&|":
                i += 1
            if command[i:i + 1] != "(":  # <(…) is a command, not an operand
                skip += 1
            continue
        elif c in ";&|\n":
            if finish():
                return True
            restart()
            # `a | b` and `a |& b` keep the pipeline; `||` and the rest end it.
            before, after = command[i - 1:i], command[i + 1:i + 2]
            if not ((c == "|" and "|" not in (before, after)) or (c == "&" and before == "|")):
                fed = fed_blocks > 0
        else:
            word.append(c)
        i += 1
    done = finish()
    flush()
    return done or found


# No agent command may signal what it did not start (issue #270). On
# 2026-11-11 a script written by a delegated worker walked the process table,
# collected 446 process groups, the first being group 1, and ran
# `kill -TERM -- -<group>` for each: every application the owner had open was
# terminated. This guard read only the typed command (`bash interrupt.sh`);
# the script it ran was tracked and edited, and nothing judged its lines for
# signalling.
#
# Three things are refused, wherever they stand in a typed command or in a
# script it runs (the walker above finds the program after `do`, inside
# `$(...)`, behind `xargs` or `command`):
#   - `kill` aimed at a process group (any target that starts with `-`, which
#     includes `-1`, every process the user owns);
#   - `pkill`, and `killall` beyond the interface agents: they choose targets
#     by name or pattern;
#   - `kill` fed by `pgrep` or `pidof` (`pgrep … | xargs kill`,
#     `kill $(pgrep …)`), the same thing in two steps;
#   - `kill` reached any way but as the bare word: by path (`/bin/kill`) or
#     behind `xargs`, `command`, `builtin`, `env`, `sudo`, `exec` and the
#     like. Those skip the shell guard's function, and a target held in a
#     variable or arriving on a pipe cannot be read here, so nothing would
#     check it. The bare word is all an agent needs.
# Listing (`kill -l`) and the probe signal 0 deliver nothing and pass. `kill 0`
# passes too: it reaches only the caller's own group.
#
# Not read: a command held in a string (`trap 'kill …' EXIT`) or built from a
# variable. There the shell guard is what refuses a group.
#
# The limit: this reads shell text. A program that makes the system call
# itself is not seen, and the shell guard (../shell-guard/kill-guard.sh) is
# what refuses a group at the moment of the call. Agents and the owner's
# applications run as one user, so the system delivers any signal that is
# sent.
# Programs whose output is processes found by a search of the process table.
# `ps`, `lsof` and `fuser` count as `pgrep` does: `kill $(lsof -ti :3000)`
# signals whatever holds the port, which may be the owner's application.
PROCESS_LOOKUPS = {"pgrep", "pidof", "ps", "lsof", "fuser"}
SIGNAL_RULE = (" Signal only process ids this command started and recorded (`cmd & pid=$!`, then "
               "`kill $pid`). Never a process group, `-1`, or a target found by name, pattern or a "
               "process search: on 2026-11-11 that terminated every application the owner had "
               "open (nix-config issue 270).")


def walk_script(text, scripts, commands):
    """Collect, from a script's text, the files it runs and its simple
    commands, including those inside the substitutions of its unquoted
    heredocs: a script's heredocs expand on purpose (see check_command), so
    what they run is read rather than refused."""
    runs_script_string(text, scripts, commands)
    for body in unquoted_heredoc_bodies(text):
        for inner in substitutions(body):
            runs_script_string(inner, scripts, commands)


def kill_targets(args):
    """The targets of `kill ARGS`, or None when it delivers nothing (a
    listing, or the probe signal 0).

    bash keeps reading options after the first signal: `-s 0 -s TERM` sends
    TERM, and in bash 3.2 so does `-s 0 -15` (builtins/kill.def: `-s` and
    `-n` do not mark the signal as seen). A probe therefore counts only when
    nothing between the option and `--` starts with `-`; a group is probed
    as `kill -0 -- -GROUP`. Otherwise every argument is read as a target, and
    a target that starts with `-` is refused."""
    first, quiet = 0, False
    if args and args[0].startswith("-") and args[0] != "--":
        if args[0] in ("-l", "-L"):
            return None
        first = 1
        quiet = args[0] == "-0"
        if args[0] in ("-s", "-n"):
            quiet = args[1:2] == ["0"]
            first = 2
    rest = args[first:]
    before = rest[:rest.index("--")] if "--" in rest else rest
    if quiet and not any(target.startswith("-") for target in before):
        return None
    return [target for target in rest if target != "--"]


def signalling(commands):
    """(the command as written, why it is refused) for each collected command
    that signals a process group or chooses its targets by name or pattern."""
    for record in commands:
        argv = record["argv"]
        if argv[0] == "builtin":
            argv = argv[2:] if argv[1:2] == ["--"] else argv[1:]
        if not argv:
            continue
        if argv[0] == "trap":
            # `trap 'COMMANDS' SIGNAL...`: the handler is shell text, and the
            # usual place for cleanup.
            handler = next((arg for arg in argv[1:] if not arg.startswith("-")), None)
            if handler:
                inner = []
                runs_script_string(handler, [], inner, 1)
                yield from signalling(inner)
            continue
        prog, args, shown = argv[0], argv[1:], " ".join(argv)
        if prog == "pkill" or (prog == "killall" and not restarts_only_ui_agents(args)):
            yield shown, f"`{prog}` chooses its targets by name or pattern."
        elif prog == "kill":
            targets = kill_targets(args)
            if targets is None:
                continue
            if any("".join(target.split()).startswith("-") for target in targets):
                yield shown, "It signals a process group, or every process the user owns."
            elif record["lookup"]:
                yield shown, "Its targets come from a search of the process table."
            elif not record["direct"] or argv is not record["argv"]:
                yield shown, ("It reaches `kill` by a path or behind a wrapper, which skips the "
                              "shell guard. Call plain `kill`.")


# Unprivileged sfltool asked the owner for an administrator password four times
# on 2026-12-19, and profiles(1) installs and removals ask for approval. The
# owner allows root reads that can never draw a dialog, and nothing else. Judged
# on every collected command, so a call inside `if`, `$(...)` or a pipeline is
# held to the same form as one typed first.
def privileged_verdict(commands):
    for record in commands:
        argv = record["argv"]
        prog = argv[0]
        lead = [w for w in record.get("lead", ())
                if w not in SHELL_KEYWORDS and not ASSIGNMENT_RE.match(w)]
        shown = " ".join(lead + [record.get("program", prog)] + argv[1:])
        if prog in PRIVILEGED_READS:
            reads = PRIVILEGED_READS[prog]
            if (lead != ["sudo", "-n"] or record.get("program") != f"/usr/bin/{prog}"
                    or len(argv) < 2 or argv[1] not in reads):
                # Short enough to survive DENIAL_LIMIT whole; the end, which a long
                # command cannot push out, holds the form to use and what to do.
                return (f"Blocked: `{shown}`\n\nOther forms can show the owner a dialog. Use only "
                        f"`sudo -n /usr/bin/{prog} {'|'.join(sorted(reads))}`. If it fails, stop "
                        "and report the exact error to your lead and the owner; never retry "
                        "another way.")
        if prog == "open" and any(a.lower().endswith(".mobileconfig") for a in argv[1:]):
            return (f"Blocked: `{shown}`\n\nOpening a configuration profile asks the owner to "
                    "approve it in System Settings. Profiles are installed only by the MDM.")
    return None


def signal_verdict(commands):
    for shown, why in signalling(commands):
        return f"Blocked: `{shown}`\n\n{why}{SIGNAL_RULE}"
    return None


# The same rule at the moment such code is written (both clients offer a hook
# on file edits: Claude Code's Edit, MultiEdit and Write, Codex's apply_patch,
# whose `tool_input.command` is the patch text). It judges the TEXT an edit
# writes, each replacement against the text it replaces, and a whole-file
# write against the file as it is. It does not rebuild the file the edit
# produces: rounds 1 to 7 of the review of #271 showed that matching every
# rule apply_patch and the edit tools use (anchors, blanks, line ends, end of
# file) is a parser of its own that keeps being wrong. So an edit whose
# meaning depends on the text around it (changing `12345` into `-1` inside
# `kill -- 12345`) is not seen here. It is seen when the script runs: the
# command hook reads an edited or untracked script it is asked to run, and the
# shell guard refuses a foreign group at the call.
#   - A shell file (by extension, by a startup file's name, by a shell shebang
#     in the file now, or in any text the edit writes) is read with the rule
#     above. Writing such a command into a string or a heredoc of one is
#     refused too: the text is judged without knowing where it lands.
#   - A source file in another language is searched, by a heuristic, for a
#     string literal that starts with a pattern-based terminator
#     (`execSync("pkill -f …")`, `["killall", name]`): it runs through `sh`,
#     which loads no shell guard, so nothing else would stop it.
# Not judged: prose, Nix modules (declaring an application restart there is
# what this guard tells agents to do), a shell file with neither a known name
# nor a shebang, and signals another language sends by system call, where a
# group the code started itself cannot be told from one it looked up.
EDIT_TOOLS = {"Edit", "Write", "MultiEdit", "apply_patch"}
# The signal guard's own sources and tests necessarily contain the code they
# refuse. Relative to the root of the machine's nix-config checkout or one of
# its linked worktrees, which main() is told with `--nix-config`; the same
# path anywhere else is judged (see guard_source).
SIGNAL_GUARD_SOURCES = ("ai/shell-guard/kill-guard.sh", "ai/shell-guard/kill-guard-test.sh",
                        "ai/shell-guard/bin/agent-signal",
                        "ai/hooks/nix-only-guard.py", "ai/hooks/nix-only-guard-test.py")
SHELL_FILE_RE = re.compile(r"\.(?:sh|bash|zsh|ksh|command)$")
SHELL_STARTUP_FILES = {".zshenv", ".zshrc", ".zprofile", ".zlogin", ".bashrc", ".bash_profile",
                       ".profile", ".envrc"}
SOURCE_FILE_RE = re.compile(r"\.(?:py|js|mjs|cjs|ts|mts|cts|tsx|jsx|rb|pl|php|lua|go|rs|swift|java|kt)$"
                            r"|(?:^|/)package\.json$")
# The name of a pattern-based terminator as a word of its own: not part of a
# longer name, whatever is around it (a quote, a path, a blank, `;`).
TERMINATOR_WORD_RE = re.compile(r"(?<![\w-])(?:/usr/bin/)?(?:pkill|killall)(?![\w-])")
# A signal to a process group, or to every process (-1), sent by another
# language's system call: `os.killpg(…)`, `os.kill(-pgid, …)`,
# `process.kill(-pid)`, Go's `syscall.Kill(-pgid, …)`, Ruby's
# `Process.kill("TERM", -pgid)`. Any case, so Go's name counts. Blunt like
# the terminator rule: a line that holds one is refused wherever it stands. A
# job whose children must go runs under `membrake exec --reap`, which stops
# its group itself.
GROUP_SIGNAL_RE = re.compile(r"(?i)(?<![a-z0-9])(?:killpg\b|kill\s*\(\s*-|kill\s*\(\s*[^()\n,]+,\s*-)")
LINE_END_RE = re.compile(r"\r\n|\r|\n")
# A whole-line comment, by the file's language: `#` in Python, Ruby and Perl,
# `//` in the C family, either in PHP. Nothing else is skipped (a block
# comment's ` * ` line, Lua's `--`), because the same start is code elsewhere
# (`* p = …` in Go, `-- n` in JavaScript); such a line is refused if it names
# a terminator, which errs the safe way.
HASH_COMMENT_FILE_RE = re.compile(r"\.(?:py|rb|pl)$")
SLASH_COMMENT_FILE_RE = re.compile(r"\.(?:js|mjs|cjs|ts|mts|cts|tsx|jsx|go|rs|swift|java|kt)$|(?:^|/)package\.json$")


def comment_line_re(path):
    if HASH_COMMENT_FILE_RE.search(path):
        return re.compile(r"\s*#")
    if SLASH_COMMENT_FILE_RE.search(path):
        return re.compile(r"\s*//")
    if path.endswith(".php"):
        return re.compile(r"\s*(?:#|//)")
    return re.compile(r"(?!)")


PATCH_FILE_RE = re.compile(r"\*\*\* (Add|Update) File: (.+)")
PATCH_MOVE_RE = re.compile(r"\*\*\* Move to: (.+)")
# The most text the check reads from one file or one replacement. A shell or
# source file's edit that writes more is refused rather than judged in part;
# an existing file larger than this counts as holding nothing.
EDIT_MAX_BYTES = 4 << 20


def read_head(full):
    """The file's start, enough for its interpreter line, as text, or ""
    when it cannot be read."""
    try:
        with open(full, "rb") as handle:
            return handle.read(SHEBANG_MAX_BYTES).decode("utf-8", "replace")
    except OSError:
        return ""


def read_text(full):
    """The file's text, or "" when it cannot be read or is too large."""
    try:
        with open(full, "rb") as handle:
            data = handle.read(EDIT_MAX_BYTES + 1)
    except OSError:
        return ""
    return "" if len(data) > EDIT_MAX_BYTES else data.decode("utf-8", "replace")


def edit_changes(tool_input):
    """(path read, path written, [(old text or None, new text)]) for each file
    an edit call writes. None stands for the whole file as it is: a Write,
    or a patch that adds a file."""
    path = tool_input.get("file_path")
    if isinstance(path, str):
        if isinstance(tool_input.get("content"), str):
            return [(path, path, [(None, tool_input["content"])])]
        edits = tool_input.get("edits")
        edits = [e for e in edits if isinstance(e, dict)] if isinstance(edits, list) else [tool_input]
        return [(path, path, [(e["old_string"], e["new_string"]) for e in edits
                              if isinstance(e.get("old_string"), str) and isinstance(e.get("new_string"), str)])]
    patch = tool_input.get("command")
    files = []
    for section in re.split(r"(?m)^(?=\*\*\* (?:Add|Update|Delete) File: )", patch) if isinstance(patch, str) else []:
        header = PATCH_FILE_RE.match(section)
        if not header:
            continue
        kind, path = header.group(1), header.group(2).strip()
        destination, changes = path, []
        for hunk in re.split(r"(?m)^@@.*$", section[header.end():]):
            old, new = [], []
            for line in hunk.split("\n"):
                move = PATCH_MOVE_RE.match(line)
                if move:
                    destination = move.group(1).strip()
                elif line.startswith("*** "):
                    continue
                elif line.startswith("+"):
                    new.append(line[1:])
                elif line.startswith("-"):
                    old.append(line[1:])
                elif line.startswith(" "):
                    old.append(line[1:])
                    new.append(line[1:])
            if old or new:
                changes.append((None if kind == "Add" else "\n".join(old), "\n".join(new)))
        files.append((path, destination, changes))
    return files


def terminator_literals(text, path, fragment=False):
    """The lines of another language's source that name a pattern-based
    terminator as a word, each line once, whole-line comments skipped.

    A blunt rule on purpose. Rounds 9 to 16 of the review of #271 each found
    a way past a finer one: reading a call's arguments, exact shapes, a
    trailing comment, which characters may stand before the name, and
    counting matches rather than lines (an indented call held two). Here a
    line that names the tool in code, in a string or in a trailing comment
    counts, and an edit that adds such a line is refused; a line the file
    already had may stay. So a new restart of an interface agent belongs in
    a Nix activation entry, which is not judged here, or is typed, and a
    variable or comment that uses the word is refused too. `fragment` is
    kept for the caller and changes nothing.

    The same goes for a line that signals a process group by system call
    (GROUP_SIGNAL_RE): no other layer sees one, because the shell guard
    covers only the shell's `kill` and the programs of that name.

    Every line end counts, a carriage return alone included: Python reads
    one as a line end, so splitting only on `\\n` let a file whose first
    line is a comment hide the rest behind it (#272)."""
    comment = comment_line_re(path)
    return [line.strip() for line in LINE_END_RE.split(text)
            if not comment.match(line)
            and (TERMINATOR_WORD_RE.search(line) or GROUP_SIGNAL_RE.search(line))]


def signalling_text(text, shell, path="", fragment=False):
    """What `text` holds that the signalling rule refuses, one entry per
    occurrence. `fragment`: the text a replacement writes, not a whole file."""
    if not shell:
        return terminator_literals(text, path, fragment)
    commands = []
    walk_script(text, [], commands)
    return [shown for shown, _why in signalling(commands)]


def guard_source(full, checkout):
    """True when `full` is one of SIGNAL_GUARD_SOURCES in the machine's
    nix-config repository: the checkout `--nix-config` names, or a linked
    worktree whose git directory is that checkout's. The file is resolved
    first, so a link from there to a file elsewhere is not one."""
    full = os.path.realpath(full)
    relative = next((source for source in SIGNAL_GUARD_SOURCES if full.endswith("/" + source)), None)
    if not checkout or relative is None:
        return False
    root = full[:-len(relative) - 1]
    if root == os.path.realpath(checkout):
        return True
    env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    try:
        found = subprocess.run(["git", "-C", root, "rev-parse", "--path-format=absolute",
                                "--git-common-dir", "--show-toplevel"],
                               capture_output=True, text=True, timeout=5, env=env)
    except (OSError, subprocess.TimeoutExpired):
        return False
    lines = found.stdout.split("\n")
    return (found.returncode == 0 and len(lines) >= 2
            and os.path.realpath(lines[0]) == os.path.realpath(os.path.join(checkout, ".git"))
            and os.path.realpath(lines[1]) == root)


def edit_verdict(tool_input, cwd=None, checkout=None):
    """The denial reason for a file edit that introduces signalling code."""
    try:
        return read_edit(tool_input, cwd, checkout)
    except (TooDeep, RecursionError):
        return TOO_DEEP


def read_edit(tool_input, cwd, checkout):
    """edit_verdict()'s work."""
    def full_path(path):
        full = os.path.expanduser(path)
        return full if os.path.isabs(full) else os.path.join(cwd or "", full)

    def shebang(text):
        return bool(SHELL_SHEBANG_RE.match(text[:SHEBANG_MAX_BYTES].encode("utf-8", "replace")))

    for path, destination, changes in edit_changes(tool_input):
        if guard_source(full_path(destination), checkout):
            continue
        existing, head = read_text(full_path(path)), read_head(full_path(path))
        named = bool(SHELL_FILE_RE.search(destination)
                     or os.path.basename(destination) in SHELL_STARTUP_FILES)
        # A replacement keeps the file's interpreter, unless one of this
        # file's replacements writes a shell shebang; a whole-file write names
        # its own.
        replaced_shell = shebang(head) or any(shebang(n) for o, n in changes if o is not None)
        for old, new in changes:
            shell = named or (shebang(new) if old is None else replaced_shell)
            if not shell and not SOURCE_FILE_RE.search(destination):
                continue
            if len(new) > EDIT_MAX_BYTES:
                return (f"Blocked: this edit writes more than {EDIT_MAX_BYTES >> 20} MB into "
                        f"{os.path.basename(destination)}, too much for the signalling check to "
                        "read. Make the change in smaller parts.")
            counts = collections.Counter(signalling_text(new, shell, destination, old is not None))
            counts.subtract(collections.Counter(
                signalling_text(existing if old is None else old, shell, destination, old is not None)))
            introduced = sorted(shown for shown, count in counts.items() if count > 0)
            if introduced:
                # The file's name, not its path: a long path would push the
                # reason out of the one pipe write a denial has (see denial()).
                return (f"Blocked: this edit to {os.path.basename(destination)} introduces "
                        f"`{introduced[0]}`.\n\nIt signals a "
                        f"process group or chooses its targets by name or pattern.{SIGNAL_RULE}")
    return None


def check_command(command, typed=True, prompts=True):
    """Rules that need the whole command, heredoc bodies included.

    split_segments() drops a heredoc fed to an interpreter as data, which is
    right for its other rules and wrong for these: `python3 - <<PY` with a
    requests.post() to the GitHub API is a write that never appears as a
    segment of its own, and an unquoted heredoc runs the substitutions in its
    body whatever program reads it.

    The first two rules are about the typed command itself: a heredoc an agent
    meant to be literal, and a script string Claude Code cannot check and so
    stops to ask the owner about. Inside a script file (`typed=False`) neither
    applies; a file is the form both denials ask for, and a script's own
    heredocs expand on purpose."""
    if typed and unquoted_heredoc_substitution(command):
        return HEREDOC_SUBSTITUTION
    if typed and prompts and runs_script_string(command):
        return STRING_EXECUTION
    if not GITHUB_API_RE.search(command) or not SCRIPT_WRITE_RE.search(command):
        return None
    for segment in re.split(r"&&|\|\||[;&|\n]", command):
        try:
            words = shlex.split(segment)
        except ValueError:
            words = segment.split()
        if any(INTERPRETERS_RE.fullmatch(os.path.basename(w)) for w in words[:3]):
            return RAW_GITHUB_WRITE
    return None


# Heavy work goes through the memory queue. On 2026-11-05 about ten agent
# sessions and the CI runners ran 31 tsc, 8 tsgolint and 92 node processes at
# once and the Mac swapped itself into a kernel kill of system daemons
# (modules/darwin/membrake.nix has the evidence). `membrake exec` waits for a
# turn when memory is short and otherwise runs the command at once, so the
# global instructions require it for heavy work; this rule makes the
# requirement hold for an agent that skipped the prose.
#
# Judged on the segment's program after runners are peeled (check() records
# whether a queue runner was among them), so `membrake exec -- vitest` and
# `timeout 60 cpu-lock run -- vitest` pass while `timeout 60 vitest` does not.
# Inspection (--version, --help, tsc --showConfig, cargo metadata) passes, but
# only where it asks the program being judged: among that program's own options
# (before any `--`), from a launcher about itself (`npx --version vitest` prints
# npx's version), or to the program a launcher runs (`npx vitest --version`).
# Past a `--`, in a just recipe's arguments, or after a bun, pnpm or yarn
# script's name (npm reads its own flags there), a flag is handed to something
# that compiles or runs first (see walk()).
# Scripts a command runs are not judged: a script already run under the queue
# is queued as a whole, and judging its lines would deny the wrapped form.
HEAVY_DENIAL = ('heavy command outside the memory queue: run it as membrake exec '
                '--label "<repo>: <what>" -- <command> (it waits for memory when the Mac '
                'is full; run long ones in the background)')
HEAVY_PROGRAMS = {"tsc", "tsgo", "tsgolint", "vitest", "jest", "playwright", "xcodebuild"}
HEAVY_CARGO = {"build", "test", "clippy", "bench", "nextest", "check"}
HEAVY_SWIFT = {"build", "test"}
PACKAGE_MANAGERS = {"bun", "pnpm", "npm", "yarn"}
# A just recipe or package script is heavy when its name says it runs tests,
# checks or builds: a heavy word that is a whole piece of the name (`unit-test`,
# `ci:build`, `scripts/verify.sh`) or that starts it (`tests`, `typecheck-all`).
# A word inside another (`latest`, `contest`, `rebuild`) is not one.
HEAVY_WORDS = ("test", "check", "typecheck", "verify", "build", "gate", "lint")
NAME_PIECES_RE = re.compile(r"[:\-_/.]")
INSPECTION_FLAGS = {"--version", "-V", "--help", "-h", "-help", "-version", "--showConfig",
                    "--init", "-list", "-showsdks", "-showBuildSettings", "-usage"}
# Playwright subcommands that download or open files rather than run tests.
PLAYWRIGHT_LIGHT = {"install", "install-deps", "show-report", "show-trace"}
# Flags whose value is a separate word, so it is not mistaken for a command.
PACKAGE_VALUE_FLAGS = {"--filter", "-F", "-C", "--dir", "--prefix", "--cwd", "--workspace"}
# `just --help`; --set takes two words, of which only the first is skipped.
JUST_VALUE_FLAGS = {"-f", "--justfile", "-d", "--working-directory", "-E", "--dotenv-path",
                    "--chooser", "--shell", "--color", "--unstable-format", "--alias-style",
                    "--ceiling", "--command-color", "--cygpath", "--dotenv-filename",
                    "--dump-format", "--evaluate-format", "--group", "--indentation",
                    "--justfile-name", "--list-heading", "--list-prefix", "--set",
                    "--shell-arg", "--tempdir", "--timestamp-format"}
JUST_OVERRIDE_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_-]*=")
JUST_INSPECTION = {"--list", "-l", "--summary", "--show", "-s", "--dry-run", "-n",
                   "--evaluate", "--dump", "--fmt", "--choose", "--version", "--help", "-h"}
# `cargo --help` and `cargo test --help`: options that take a separate word, which
# stands between `cargo` and its subcommand (`cargo --config net.offline=true
# test`). The same for `swift build --help`, SwiftPM's options.
CARGO_VALUE_FLAGS = {"--config", "-Z", "--color", "-C", "--manifest-path", "-m", "--target-dir",
                     "--lockfile-path", "--explain"}
SWIFT_VALUE_FLAGS = {"--package-path", "--scratch-path", "--cache-path", "--config-path",
                     "--security-path", "-c", "--configuration", "--triple", "--sdk",
                     "--toolchain", "--swift-sdk", "--sanitize", "-Xcc", "-Xswiftc", "-Xlinker",
                     "-Xcxx", "-j", "--jobs", "--build-system"}


def heavy_name(name):
    """True for a just recipe or package script named for tests, checks or builds."""
    name = name.lower()
    return name.startswith(HEAVY_WORDS) or any(p in HEAVY_WORDS for p in NAME_PIECES_RE.split(name))


def walk(args, value_flags=()):
    """Classify the words of `args` as a program's option parser would.

    Pairs of (kind, index into args): "flag" (starts with `-`), "value" (the word
    after a flag in `value_flags`), "word", "dash" (the `--`), and "rest" for each
    word after it. Only what comes before `--` can be an option of this program;
    what follows belongs to whatever it runs (`cargo test -- --help` compiles, then
    hands --help to the test binary). A "rest" word is still a word of the
    program's own command line: `npm run -- test` runs the script `test`, so
    callers that look for the command or script name take "word" and "rest"
    alike and only the flags are confined to what comes before `--`."""
    out, i = [], 0
    while i < len(args):
        if args[i] == "--":
            out.append(("dash", i))
            out.extend(("rest", j) for j in range(i + 1, len(args)))
            break
        if args[i] in value_flags:
            out.append(("flag", i))
            if i + 1 < len(args):
                out.append(("value", i + 1))
            i += 2
        else:
            out.append(("flag" if args[i].startswith("-") else "word", i))
            i += 1
    return out


def positionals(args, value_flags=()):
    """The words of `args` that are neither options nor the value of an option."""
    return [args[i] for kind, i in walk(args, value_flags) if kind in ("word", "rest")]


# On 2026-12-03, ten agent shells waited up to two days for conditions that never arrived.
UNBOUNDED_WAIT = ("Blocked: a wait with no time limit can outlive its condition. On 2026-12-03, "
                  "ten such shells waited up to two days. Run `gtimeout <seconds> <command>`. "
                  "For a loop, use a script file and run `gtimeout <seconds> bash <file>`. "
                  "Claude Code's Monitor tool also ends on its own timeout.")
TAIL_VALUE_FLAGS = {"-c", "--bytes", "-n", "--lines", "-s", "--sleep-interval", "--pid",
                    "--max-unchanged-stats"}


def wait_verdict(commands):
    for record in commands:
        if record.get("polling"):
            return UNBOUNDED_WAIT
        prog, *args = record["argv"]
        if prog in ("tail", "gtail") and not record.get("timed"):
            for kind, i in walk(args, TAIL_VALUE_FLAGS):
                # BSD tail also follows with a count in front: -100f, +1f.
                if kind == "flag" and (args[i] == "--follow" or args[i].startswith("--follow=")
                                       or re.match(r"-[0-9A-Za-z]*[fF]", args[i])):
                    return UNBOUNDED_WAIT
                if i == 0 and re.fullmatch(r"\+[0-9]*[bcl]?[fF]", args[i]):
                    return UNBOUNDED_WAIT
    return None


def inspecting(args, value_flags=()):
    """True when `args` ask the program itself for help, a version or its
    configuration: an inspection flag among its own options (see walk())."""
    return any(kind == "flag" and args[i] in INSPECTION_FLAGS for kind, i in walk(args, value_flags))


# What `--version` and `--help` mean to the package managers and launchers
# themselves, observed with npm 11.19.0 and bun 1.4.3 (`npm -v`, `npm -h`,
# `bunx -v`, `bunx -h`; `-V` and `--showConfig` are not inspection there, they
# are unknown options, and `npm exec --showConfig -- vitest run` runs vitest).
# pnpm and yarn are not installed here: they accept the same four.
LAUNCHER_INSPECTION = {"--version": "version", "-v": "version", "--help": "help", "-h": "help"}


def asks_inspection(flags):
    """True when these flags, in order, leave a launcher or package manager asked
    for its own version or help. The last occurrence of each decides, as npm's
    parser does (`npm --version --version=false exec -- vitest` runs vitest).
    Only a bare flag or `=true` asks; any other value is a cancellation or
    something not known to ask, and a command is then judged as the work it runs."""
    asked = {}
    for flag in flags:
        name, attached, value = flag.partition("=")
        topic = LAUNCHER_INSPECTION.get(name)
        if topic:
            asked[topic] = not attached or value == "true"
    return any(asked.values())


# Programs that launch another program named by their first positional word:
# `npx vitest`, `bunx tsc`. Package managers do the same through a subcommand
# (`pnpm exec vitest`, `yarn dlx tsc`), and `nix develop|shell` through `-c`.
PACKAGE_LAUNCHERS = {"npx", "bunx", "pnpx"}
PACKAGE_LAUNCH_SUBCOMMANDS = {"exec", "dlx", "x"}
# Each launcher's own options: those that take a separate word (so the word after
# `--package typescript` is the program, not the package) and those whose word is
# a shell command line (`npx -c 'tsc --noEmit'`, `pnpm dlx -c '…'`). npm's and
# bun's are from `npm exec --help` and `bunx --help`; pnpm and yarn are not
# installed here, so theirs are not checked against a binary.
NPM_EXEC = ({"--package", "-p", "--workspace", "-w", "--allow-scripts", "--prefix", "--cache",
             "--registry", "--userconfig", "--globalconfig", "--loglevel"}, {"--call", "-c"})
BUN_X = ({"--package", "-p"}, set())
PNPM_DLX = ({"--package", "-p", "--filter", "-F", "--dir", "-C", "--reporter", "--loglevel",
             "--allow-build", "--workspace-concurrency"}, {"--shell-mode", "-c"})
YARN_DLX = ({"--package", "-p"}, set())
LAUNCHER_OPTIONS = {"npx": NPM_EXEC, "npm": NPM_EXEC, "bunx": BUN_X, "bun": BUN_X,
                    "pnpx": PNPM_DLX, "pnpm": PNPM_DLX, "yarn": YARN_DLX}


def package_command(word):
    """The program a launcher word names: `vitest@latest` and `@scope/tool@1.2`
    run `vitest` and `tool`."""
    name = os.path.basename(word)
    return name.split("@", 1)[0] or name


# Message arguments that are only ever text: `git commit -m`, `git tag -m`,
# `gh pr create --body`. split_segments() has no quote context, so a quoted
# message whose body reports `bun run lint exit 0` on its own line, or says
# `lint; vitest passed`, was judged as a command (nix-config#264).
# Only built-in subcommands, named directly after the program: Git and gh
# both refuse an alias that shadows a built-in, while an arbitrary Git alias
# (`git -c alias.x='!…' x -m '…'`) can run its "message".
MESSAGE_FLAGS = {
    ("git", "commit"): {"-m", "--message"},
    ("git", "tag"): {"-m", "--message"},
    ("git", "merge"): {"-m"},
    ("git", "stash"): {"-m", "--message"},
    ("gh", "pr"): {"-b", "--body", "-t", "--title"},
    ("gh", "issue"): {"-b", "--body", "-t", "--title"},
    ("gh", "release"): {"-n", "--notes", "-t", "--title"},
}


# Built-in subcommands a command line may consist of for its messages to be
# blanked. Every command in the line must be one of these, named directly
# after the program: then nothing else in the line can define, alias, trap,
# source or evaluate anything that would make `git` or `gh` run its message.
# Git and gh both refuse aliases that shadow built-ins.
PLAIN_SUBCOMMANDS = {
    "git": {"add", "commit", "tag", "merge", "stash", "status", "log", "diff", "show",
            "fetch", "pull", "push", "switch", "checkout", "branch", "restore", "rm", "mv"},
    "gh": {"pr", "issue", "release"},
}
# The only characters the scan accepts outside quotes. Anything else —
# expansions, globs, braces, redirections, subshells, history — means the
# shell may do something this scan does not model, so the command is left
# for the guard's ordinary rules, exactly as before.
PLAIN_UNQUOTED = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_./=:@%+,-")


def blank_literal_messages(command):
    """`command` with the text of literal quoted message arguments removed.

    Only a message that cannot run anything is blanked: a single-quoted word,
    or a double-quoted one with no `$`, backtick or backslash in it, given
    whole as the value of a flag in MESSAGE_FLAGS, right after a built-in
    data subcommand (`git commit -m '…'`, `--message="…"`). Removing such text
    changes nothing the shell executes.

    The scan is an allow-list. Every command in the line must be `git` or
    `gh` with a PLAIN_SUBCOMMANDS subcommand; outside quotes only
    PLAIN_UNQUOTED characters, blanks, `;`, `&`, `|`, newlines, `#` comments
    and backslash escapes; a double-quoted word must hold no `$`, backtick or
    backslash; quotes must balance; no `<<` anywhere (the guard's heredoc
    stripping does not read quotes). Any other command is returned unchanged,
    so the guard judges it exactly as before."""
    if "<<" in command:
        return command
    # `started` is whether a word has begun, even as an empty quoted word
    # (`''`): the shell treats `''#` as an argument, not a comment.
    out, words, word, started = [], [], "", False
    i, n = 0, len(command)

    def invocation():
        # The command's words with git's leading `-C <dir>` pairs removed:
        # `-C` only changes git's working directory (unlike `-c`, which sets
        # configuration and is not skipped).
        rest = words[1:]
        if words[:1] == ["git"]:
            while rest[:1] == ["-C"] and len(rest) >= 2:
                rest = rest[2:]
        return words[:1] + rest

    def flag_before():
        call = invocation()
        flags = MESSAGE_FLAGS.get(tuple(call[:2])) if len(call) >= 2 else None
        if not flags:
            return False
        if started:  # only `--message="…"` may precede the quote in its word
            name, eq, rest = word.partition("=")
            return eq == "=" and not rest and name in flags
        return call[-1] in flags

    def end_word():
        nonlocal word, started
        if started:
            words.append(word)
        word, started = "", False

    def plain_command():
        # True when the command just ended is empty or a plain git/gh call.
        end_word()
        call = invocation()
        return not words or (
            len(call) >= 2 and call[1] in PLAIN_SUBCOMMANDS.get(call[0], ()))

    while i < n:
        c = command[i]
        if c == "\\":
            escaped = command[i + 1:i + 2]
            if escaped in ("", "\n"):
                return command  # line continuation: joined before comments are read
            out.append(command[i:i + 2])
            word += escaped
            started = True
            i += 2
        elif c in "'\"":
            close = command.find(c, i + 1)
            if close == -1:
                return command  # unbalanced: not this scan's to judge
            body = command[i + 1:close]
            if c == '"' and re.search(r"[$`\\]", body):
                return command  # an expansion inside double quotes
            if flag_before() and (close + 1 == n or command[close + 1] in " \t\n;&|"):
                out.append(c + c)
            else:
                out.append(command[i:close + 1])
            word += body
            started = True
            i = close + 1
        elif c in " \t":
            end_word()
            out.append(c)
            i += 1
        elif c in ";&|\n":
            if not plain_command():
                return command
            words = []
            out.append(c)
            i += 1
        elif c == "#" and not started:
            close = command.find("\n", i)
            close = n if close == -1 else close
            out.append(command[i:close])
            i = close
        elif c in PLAIN_UNQUOTED or c == "#":
            out.append(c)
            word += c
            started = True
            i += 1
        else:
            return command  # an unquoted character this scan does not model
    if not plain_command():
        return command
    return "".join(out)


def heavy_line(text):
    """True when a shell command line, such as an `npx --call` string, runs a
    heavy command outside the queue."""
    for segment in split_segments(text):
        try:
            tokens = shlex.split(segment)
        except ValueError:
            tokens = [t.strip("'\"") for t in segment.split()]
        queued = False
        while tokens:
            layer = peel(tokens)
            if layer is None:
                break
            tokens, via_queue = layer
            queued = queued or via_queue
        if tokens and not queued and is_heavy(os.path.basename(tokens[0]), tokens[1:]):
            return True
    return False


def launcher_heavy(launcher, args):
    """True when `launcher` (`npx`, or `exec`/`dlx` of a package manager) with
    these arguments runs a heavy command. Its own options come first; the first
    word after them (also past a `--`) is the program, and everything after that
    is the program's. An inspection flag among the launcher's options asks the
    launcher itself, which runs nothing (`npx --version vitest` prints npx's
    version); only the launcher's real ones count, and a later `=false` cancels."""
    value_flags, call_flags = LAUNCHER_OPTIONS[launcher]
    parts = walk(args, value_flags | call_flags)
    program = next((n for n, (kind, _) in enumerate(parts) if kind in ("word", "rest")), len(parts))
    options = parts[:program]
    if asks_inspection(args[i] for kind, i in options if kind == "flag"):
        return False
    for n, (kind, i) in enumerate(options):
        word = args[i]
        if kind != "flag":
            continue
        if word in call_flags and n + 1 < len(options):
            return heavy_line(args[options[n + 1][1]])
        for flag in call_flags:
            if word.startswith(flag + "="):
                return heavy_line(word[len(flag) + 1:])
    if program == len(parts):
        return False
    at = parts[program][1]
    return is_heavy(package_command(args[at]), args[at + 1:])


def manager_flags(prog):
    return PACKAGE_VALUE_FLAGS | ({"-w"} if prog == "npm" else set())


def is_heavy(prog, args):
    """True when this program, run bare, is one of the known heavy commands."""
    if prog in PACKAGE_LAUNCHERS:
        return launcher_heavy(prog, args)
    if prog in PACKAGE_MANAGERS:
        parts = walk(args, manager_flags(prog))
        words = [i for kind, i in parts if kind in ("word", "rest")]
        if not words:
            return False
        # Flags before the subcommand are the manager's own: `npm --version
        # exec vitest` prints a version.
        if asks_inspection(args[i] for kind, i in parts if kind == "flag" and i < words[0]):
            return False
        if args[words[0]] in PACKAGE_LAUNCH_SUBCOMMANDS:
            return launcher_heavy(prog, args[words[0] + 1:])
        # A script: `test`, or `run NAME` for a heavy name. Flags after the script
        # are its own arguments, except where the manager reads them first: npm
        # until `--`, and bun's built-in `bun test`.
        if args[words[0]] == "test":
            script_at = words[0]
        elif args[words[0]] in ("run", "run-script") and len(words) > 1 \
                and heavy_name(args[words[1]]):
            script_at = words[1]
        else:
            return False
        reads_flags_after = prog == "npm" or (prog == "bun" and script_at == words[0])
        return not asks_inspection(args[i] for kind, i in parts
                                   if kind == "flag" and (i < script_at or reads_flags_after))
    if prog == "nix":
        for flag in ("-c", "--command"):
            if flag in args and args.index(flag) + 1 < len(args):
                i = args.index(flag)
                return is_heavy(os.path.basename(args[i + 1]), args[i + 2:])
        return False
    if prog in SHELL_INTERPRETERS:  # `bash scripts/run-gate.sh`
        words = positionals(args)
        return bool(words) and fnmatch.fnmatch(os.path.basename(words[0]), "run-gate*")
    if fnmatch.fnmatch(prog, "run-gate*"):
        return True
    if prog == "just":
        # just's options come before the first recipe; after it a flag is that
        # recipe's argument (`just test --dry-run` runs test).
        parts = walk(args, JUST_VALUE_FLAGS)
        # `--set NAME VALUE` takes two words; walk() keeps the first as its value.
        second = {i + 2 for kind, i in parts if kind == "flag" and args[i] == "--set"}
        parts = [(kind, i) for kind, i in parts if i not in second]
        for kind, i in parts:
            if kind in ("word", "dash", "rest"):
                break
            if kind == "flag" and args[i] in JUST_INSPECTION:
                return False
        # Only the recipe name is judged. Its arguments are free text (`just wt
        # fix/test-flakes` names a branch), and just cannot be told apart from
        # a second recipe without reading the justfile; `just build test` is
        # caught by its first recipe.
        # Overrides (`just mode=release test`) come before it and are not it.
        recipe = next((args[i] for kind, i in parts if kind in ("word", "rest")
                       and not JUST_OVERRIDE_RE.match(args[i])), None)
        return recipe is not None and heavy_name(recipe)
    value_flags = CARGO_VALUE_FLAGS if prog == "cargo" else SWIFT_VALUE_FLAGS if prog == "swift" else ()
    if inspecting(args, value_flags):
        return False
    if prog == "playwright":
        words = positionals(args)
        return bool(words) and words[0] not in PLAYWRIGHT_LIGHT
    if prog in HEAVY_PROGRAMS:
        return True
    if prog in ("cargo", "swift"):
        # `cargo +nightly test`: a toolchain selector is not the subcommand.
        words = [args[i] for kind, i in walk(args, value_flags)
                 if kind == "word" and not args[i].startswith("+")]
        return bool(words) and words[0] in (HEAVY_CARGO if prog == "cargo" else HEAVY_SWIFT)
    return False


def check(segment, typed=True, heavy=True, others=True):
    """The denial reason for one segment. `heavy` and `others` select the
    heavy-command rule and every other rule; command_verdict() judges the
    heavy rule on literal-message-blanked segments and the rest on the
    command as typed, with the same tokenising and peeling for both."""
    raw = segment.strip()
    try:
        tokens = shlex.split(raw)
    except ValueError:
        tokens = raw.split()
    if not tokens:
        return None

    # Peel wrappers, runners and leading VAR=value assignments. The biometric
    # rule is judged at every layer, so a runner cannot hide an `env -i`.
    queued = False
    while tokens:
        if others and reenables_app_integration(tokens):
            return ("Blocked: setting, unsetting or dropping OP_BIOMETRIC_UNLOCK_ENABLED (including "
                    "`env -i`). Agent commands run with it false so nothing they run can reach the "
                    "1Password desktop app or raise a Touch ID prompt. The steps that need the owner "
                    "have declared commands that ask deliberately; see the credentials rules.")
        layer = peel(tokens)
        if layer is None:
            break
        tokens, via_queue = layer
        queued = queued or via_queue
    if not tokens:
        return None

    prog = os.path.basename(tokens[0])
    args = tokens[1:]
    flagless = [a for a in args if not a.startswith("-")]
    sub = flagless[0] if flagless else ""

    if heavy and typed and not queued and is_heavy(prog, args):
        return HEAVY_DENIAL
    if not others:
        return None

    credential = credential_boundary(raw, prog)
    if credential:
        return credential

    if prog in ALLOWED_PROGRAMS:
        return None

    if raw_github_write(prog, args, raw):
        return RAW_GITHUB_WRITE

    def blocked(what):
        return (f"Blocked: `{raw.strip()}`\n\n{what} changes the machine outside Nix. "
                f"Declare it in the nix-config repo and apply with `darwin-rebuild switch`.")

    if prog == "defaults" and any(t in ("write", "delete", "rename", "import") for t in args):
        return blocked("`defaults write/delete`")
    if prog == "tccutil":
        return blocked("`tccutil`")
    if prog == "launchctl" and sub in {"load", "unload", "kickstart", "bootstrap",
                                       "bootout", "enable", "disable", "start",
                                       "stop", "remove", "submit", "setenv", "unsetenv"}:
        return blocked(f"`launchctl {sub}`")
    if prog == "brew" and sub in {"install", "uninstall", "remove", "rm", "upgrade",
                                  "reinstall", "tap", "untap", "link", "unlink", "bundle"}:
        return blocked(f"`brew {sub}`")
    if prog == "mas" and sub in {"install", "upgrade", "uninstall"}:
        return blocked(f"`mas {sub}`")
    if prog in {"npm", "pnpm", "yarn", "bun"} and sub in {"install", "i", "add"} \
            and any(a in ("-g", "--global") for a in args):
        return blocked(f"`{prog}` global install")
    if installs_python_packages_outside_uv(prog, args, raw):
        return (f"Blocked: `{raw.strip()}`\n\nuv owns Python on this Mac: never install into an "
                "interpreter or pass --break-system-packages. Use `uv run --with PKG`, PEP 723 "
                "script metadata with `uv run`, or a project venv (`uv venv`, `uv pip install`, "
                "`uv sync`).")
    if prog in {"cargo", "gem", "go"} and sub == "install":
        return blocked(f"`{prog} install`")
    if prog == "softwareupdate":
        return blocked("`softwareupdate`")
    if prog == "systemextensionsctl" and sub != "list":
        return blocked("`systemextensionsctl`")
    if prog == "csrutil" and sub != "status":
        return blocked("`csrutil`")
    if prog == "scutil" and any(a.startswith("--set") for a in args):
        return blocked("`scutil --set`")
    # duti -x/-l only query the handler database; -s writes it.
    if prog == "duti" and not any(a.startswith(("-x", "-l")) for a in args):
        return blocked("`duti -s`")
    if prog in {"chflags", "nvram", "spctl", "dscl", "diskutil"}:
        return blocked(f"`{prog}`")
    if prog == "mdutil" and any(a in ("-i", "-E", "-a") for a in args):
        return blocked("`mdutil`")

    # Writes aimed at user application state.
    # A link made inside iCloud Drive could lead later writes anywhere, so
    # `ln` gets no exemption.
    beside = None if prog == "ln" else words_beside_icloud_documents(raw)
    if beside is not None:
        if (prog in PATH_WRITERS or ">" in raw) and any(PROTECTED_WORD_RE.search(w) for w in beside):
            return blocked(f"`{prog}` or a redirection into ~/Library or ~/.config")
        return None
    if prog in PATH_WRITERS and PROTECTED_PATH_RE.search(raw):
        return blocked(f"`{prog}` into ~/Library or ~/.config")
    if re.search(r">>?\s*(?:~|\$HOME|\$\{HOME\}|" + re.escape(HOME) + r")/(?:Library|\.config)/", raw):
        return blocked("shell redirection into ~/Library or ~/.config")

    return None


# The guard judged only the typed command, so a script file it ran was never
# read: on 2026-10-30 an agent's `bash probe.sh` created and filled a
# directory under ~/Library/Caches with `DST="$HOME/Library/…"; mkdir -p
# "$DST"; cp -R … "$DST/"`, the very writes the guard denies when typed, and
# the global policy tells agents to put multi-step work in such files. A file
# a command executes as shell is now judged by the same rules, line by line,
# with its simple NAME=value assignments expanded first, and so is any file it
# runs in turn. Reading a file changes nothing, so a missing or unreadable
# file, or a path built from a variable the guard cannot resolve, is skipped
# rather than denied.
#
# A script git tracks, unchanged from its index entry, is the repository's
# own mechanism and passes, as `just` recipes do: another repository's
# Connect loader clears inherited OP_* variables before loading its own, and
# nix-config's setup scripts do what only the owner's setup may. Measured on
# 2026-10-31 over 3,359 scripts on this Mac (repositories' tracked scripts,
# agents' scratchpads, Codex run scripts): 15 s in all, none over 0.5 s.
SHEBANG_MAX_BYTES = 4096
SHELL_SHEBANG_RE = re.compile(rb"#![ \t]*/\S*/(?:env[ \t]+(?:-\S+[ \t]+)*)?(?:ba|z|da|k)?sh\b")
SCRIPT_MAX_BYTES = 1 << 20
# Every script a command runs is read once and whole, however deep, and so is
# every script those run. A command that reaches more different scripts than
# this is refused rather than read in part.
SCRIPT_MAX_FILES = 64
# And no more text than this in all, so the answer comes within the hook's
# ten seconds (about a second per megabyte, measured 2026-11-11): 64 files of
# 1 MB each would take a minute, and a late refusal is dropped.
SCRIPT_MAX_TOTAL_BYTES = 4 << 20
UNREAD_SCRIPT = ("Blocked: {what} for the command guard to read, so what it runs cannot be "
                 "judged. Run a smaller script, or fewer scripts at once.")
ASSIGNMENT_LINE_RE = re.compile(
    r"^\s*(?:(?:export|local|readonly|declare|typeset)\s+(?:-\S+\s+)*)?"
    r"([A-Za-z_][A-Za-z0-9_]*)=(.*)$")
VARIABLE_RE = re.compile(r"\$(?:\{([A-Za-z_][A-Za-z0-9_]*)\}|([A-Za-z_][A-Za-z0-9_]*))")


def expand_assignments(text):
    """Substitute each simple `NAME=value` into the lines after it.

    Only a value that is one shell word after quote removal is recorded. Any
    `$NAME` inside it is expanded from earlier assignments; anything the guard
    cannot know (`$(...)`, an unassigned variable) stays as written."""
    values = {}
    out = []

    def substitute(match):
        name = match.group(1) or match.group(2)
        return values.get(name, match.group(0))

    for line in text.split("\n"):
        if values and "$" in line:
            line = VARIABLE_RE.sub(substitute, line)
        match = ASSIGNMENT_LINE_RE.match(line)
        if match:
            try:
                words = shlex.split(match.group(2))
            except ValueError:
                words = []
            if len(words) == 1:
                values[match.group(1)] = words[0]
        out.append(line)
    return "\n".join(out)


def repository_script(full):
    """True when the file is committed and unchanged since: its contents
    match HEAD. Not the index: staging is a step any agent takes, so what an
    agent wrote would be trusted the moment it ran `git add` (an eighth-pass
    finding).

    Inherited GIT_DIR / GIT_INDEX_FILE / GIT_WORK_TREE (set inside git hooks)
    would point git at another repository's index, so git finds the file's
    own repository from its directory instead."""
    directory = os.path.dirname(full)
    env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    try:
        tracked = subprocess.run(["git", "-C", directory, "ls-files", "--error-unmatch", "--", full],
                                 capture_output=True, timeout=5, env=env)
        if tracked.returncode != 0:
            return False
        unchanged = subprocess.run(["git", "-C", directory, "diff", "--quiet", "HEAD", "--", full],
                                   capture_output=True, timeout=5, env=env)
        return unchanged.returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        return False


# The documented manual Apple Business run, typed exactly as
# `sudo -n /run/current-system/sw/bin/nix-config-apple-business plan` (or
# apply, status, or the -studio wrapper), is the repository's own mechanism: its
# scripts hand the Connect loader the env path under ~/.config/op, which
# policy allows, and it keeps every secret away from the agent's output.
# Read as agent text that path refused it on 2026-12-20. Only this exact form
# skips reading the scripts it runs, and only when the wrapper resolves into
# the active system's closure, which only a rebuild changes. Anything else,
# such as calling an internal field reader directly or tracing the wrapper
# with `bash -x`, is judged as before. The closure query takes under 0.1 s
# (912 paths, measured 2026-12-20); a failed query trusts nothing.
SYSTEM_PROFILE = "/run/current-system"
STORE_DIR = "/nix/store"
_system_closure = None


def system_script(full):
    """True when the file lies inside a store path of the active system."""
    global _system_closure
    if not full.startswith(STORE_DIR + "/"):
        return False
    root = STORE_DIR + "/" + full[len(STORE_DIR) + 1:].split("/", 1)[0]
    if _system_closure is None:
        try:
            listed = subprocess.run([SYSTEM_PROFILE + "/sw/bin/nix-store", "--query", "--requisites",
                                     SYSTEM_PROFILE], capture_output=True, text=True, timeout=5)
            _system_closure = set(listed.stdout.split()) if listed.returncode == 0 else set()
        except (OSError, subprocess.TimeoutExpired):
            _system_closure = set()
    return root in _system_closure


def declared_entry(command):
    """True when the typed command is exactly a documented manual run."""
    match = re.fullmatch(r"sudo -n (" + re.escape(SYSTEM_PROFILE)
                         + r"/sw/bin/nix-config-apple-business(?:-studio)?) (?:plan|apply|status)", command.strip())
    return bool(match) and system_script(os.path.realpath(match.group(1)))


def script_verdict(path, kind, cwd, depth, seen):
    """The denial reason for a file a command runs as shell, or None.

    Each file is read once, whole, with every script it runs followed in
    turn; `seen` holds the files read so far in this command, so a file is
    never read twice and a cycle ends. A file the hook knows it runs but
    cannot read (over SCRIPT_MAX_BYTES, or past SCRIPT_MAX_FILES in one
    command) is refused, except a committed, unchanged script over the size,
    which is not read: the edit check leaves some changes to this reader, so
    passing what it cannot read would be a hole. `depth` only counts the
    nesting for the caller."""
    if "$" in path or "`" in path:
        return None
    full = os.path.expanduser(path)
    if not os.path.isabs(full):
        if not cwd:
            return None
        full = os.path.join(cwd, full)
    full = os.path.realpath(full)
    if full in seen or not os.path.isfile(full) or guard_source(full, GUARD_CHECKOUT):
        return None
    try:
        with open(full, "rb") as handle:
            data = handle.read(SHEBANG_MAX_BYTES)
            # A program run by path is shell when its shebang says so, or its
            # name does: a `.sh` file with no shebang still runs as shell.
            names = (path, full)
            if kind == "program" and not (
                    SHELL_SHEBANG_RE.match(data) or any(SHELL_FILE_RE.search(name) for name in names)
                    or any(os.path.basename(name) in SHELL_STARTUP_FILES for name in names)):
                if INTERPRETER_SHEBANG_RE.match(data) or SOURCE_FILE_RE.search(full):
                    handle.close()
                    reason = source_verdict(full, cwd, seen)  # another language's script
                    return None if reason == "missing" else reason
                return None  # a binary
            if len(seen) >= SCRIPT_MAX_FILES:
                return UNREAD_SCRIPT.format(what=f"this command runs more than {SCRIPT_MAX_FILES} scripts, "
                                                 "too many")
            # The bytes already read, recorded as they were read: a file
            # read earlier may be gone by now (an eleventh-pass finding).
            if sum(seen.values()) + os.path.getsize(full) > SCRIPT_MAX_TOTAL_BYTES:
                return UNREAD_SCRIPT.format(what=f"the scripts this command runs hold more than "
                                                 f"{SCRIPT_MAX_TOTAL_BYTES >> 20} MB, too much")
            data += handle.read(SCRIPT_MAX_BYTES + 1 - len(data))
            seen[full] = len(data)
    except OSError:
        return None
    if len(data) > SCRIPT_MAX_BYTES:
        if repository_script(full):
            return None
        return UNREAD_SCRIPT.format(what=f"the script {os.path.basename(path)} is larger than "
                                         f"{SCRIPT_MAX_BYTES >> 20} MB, too large")
    text = expand_assignments(data.decode("utf-8", "replace"))
    if repository_script(full):
        # Its own lines pass, but not the files it runs: on 2026-11-11 the
        # typed script and the one below it were unchanged, and the edited
        # file was the one they sourced. The privileged-read rule holds even
        # here: a committed script draws the same dialog a typed command does.
        inner, commands = [], []
        walk_script(text, inner, commands)
        reason = privileged_verdict(commands)
        for inner_path, inner_kind in ([] if reason else inner):
            reason = script_verdict(inner_path, inner_kind, cwd, depth + 1, seen)
            if reason:
                break
    else:
        reason = command_verdict(text, cwd, depth + 1, seen, typed=False)
    # The file's name, not its path, for the same reason as in edit_verdict().
    return reason and f"Blocked: the script {os.path.basename(path)} would run this.\n\n{reason}"


# Another language's code a command runs, judged where the program it runs
# can be told from its words (run_target):
#   - the program text an interpreter is handed (`python3 -c …`, `-Bc`,
#     `node -pe …`, `--eval=…`, `perl -lne …`, `php -r …`, `deno eval …`) and
#     a heredoc whose command runs an interpreter, however it is reached
#     (`sudo`, `membrake exec … --`, `cat <<'PY' | python3 -`), searched for
#     a group signal (GROUP_SIGNAL_RE) only, since a heredoc that writes a
#     Nix module or a note may name a terminator; a terminator an interpreter
#     actually runs reaches the shell guard's program of that name;
#   - every source file among an interpreter's arguments, up to `-m` (so an
#     option the guard does not know cannot hide the script:
#     `python3 -I x.py`, `bun run x.ts`, `tsx watch x.ts`), also behind a
#     launcher (`uv run cleanup.py`, `npx tsx stop.ts`,
#     `nix develop .#default -c python3 …`, `mise exec python@3.12 -- …`) or
#     run by its own shebang (`./cleanup.py`), judged as the edit check
#     judges one, unless it is committed and unchanged or is one of the
#     guard's own sources; a file over 1 MB, a bundle such as
#     `node_modules/.bin` holds, is read in its first megabyte. A file a
#     formatter, linter or test runner is given (`npx prettier --write x.ts`,
#     `python3 -m black x.py`) is not run, and not judged;
#   - a heredoc whose command names a script the same command runs, existing
#     or not, searched as inline text is (`cat > x.py <<'EOF' … EOF` then
#     `python3 x.py`).
# Not read: a module (`python3 -m pkg.stop`), a script without a source
# extension given to an interpreter (`node cleanup`), and a script written
# by `printf`, `echo` or `tee` without a heredoc and run in the same command.
INTERPRETER_SHEBANG_RE = re.compile(
    rb"#![ \t]*/\S*/(?:env[ \t]+(?:-\S+[ \t]+)*)?(?:python[0-9.]*|node|nodejs|deno|bun|ruby|perl|php|tsx|ts-node)\b")
SOURCE_INTERPRETER_RE = re.compile(r"(?:python[0-9.]*|node|nodejs|deno|bun|ruby|perl|php|tsx|ts-node)")
# Launchers in front of an interpreter or a script, the words they take
# before it, and their options that take a value. A word holding `#`, `@` or
# `:` is a flake reference, a tool version or a path (`.#default`,
# `nixpkgs#python3`, `python@3.12`, `path:.`); its last part may name the
# interpreter.
SOURCE_RUNNERS = {"uv", "uvx", "npx", "pnpm", "pnpx", "bunx", "yarn", "nix", "mise"}
RUNNER_WORDS = {"run", "exec", "x", "dlx", "develop", "shell", "tool", "--"}
RUNNER_VALUE_OPTIONS = {"--with", "--python", "-p", "--project", "--directory", "--env-file", "--extra",
                        "--group", "--package", "--from", "--filter", "-F", "-C", "--dir"}


def inline_flag_re(interpreter):
    """The options after which this interpreter's next argument is program
    text, alone or at the end of a cluster (`-Bc`, `-lne`)."""
    if interpreter.startswith("python"):
        return re.compile(r"-[A-Za-z]*c")
    if interpreter == "perl":
        return re.compile(r"-[A-Za-z]*[eE]")
    if interpreter == "ruby":
        return re.compile(r"-[A-Za-z]*e")
    if interpreter == "php":
        return re.compile(r"-r")
    return re.compile(r"-[A-Za-z]*[ep]|--eval|--print")  # node, bun, tsx, ts-node, deno


# The machine's nix-config checkout (`--nix-config`), whose signal guard
# sources may be run though they hold what they refuse (see guard_source).
GUARD_CHECKOUT = None


def group_signal_line(text):
    return next((line.strip() for line in LINE_END_RE.split(text) if GROUP_SIGNAL_RE.search(line)), None)


def run_target(argv):
    """(program texts, script paths) for a command that runs another
    language's program, or None when it runs none that can be told."""
    index, interpreter = 0, None
    while interpreter is None:
        if index >= len(argv):
            return None
        word = argv[index]
        name = os.path.basename(word)
        interpreter = next((part for part in (name, name.split("@")[0], re.split(r"[#:]", name)[-1])
                            if SOURCE_INTERPRETER_RE.fullmatch(part)), None)
        if interpreter is not None:
            break
        if index == 0:
            if name not in SOURCE_RUNNERS:
                return None
        elif word in RUNNER_VALUE_OPTIONS:
            index += 1
        elif not (word.startswith("-") or ASSIGNMENT_RE.match(word) or word in RUNNER_WORDS
                  or re.search(r"[#@:]", word)):
            # `uv run x.py` runs the file; `pnpm exec eslint x.ts` runs
            # something else, which is given the file.
            return ([], [word]) if SOURCE_FILE_RE.search(word) else None
        index += 1
    texts, scripts, index = [], [], index + 1
    if interpreter == "deno" and argv[index:index + 1] == ["eval"]:
        return argv[index + 1:index + 2], []
    inline = inline_flag_re(interpreter)
    while index < len(argv):
        word = argv[index]
        if word == "-m":
            break  # a module, not a file: `python3 -m black x.py`
        if word.startswith("-") and word not in ("-", "--"):
            # Every option's own text is searched: `-c'…'` and `--eval=…`
            # carry program text attached.
            texts.append(word)
            if inline.fullmatch(word):
                texts += argv[index + 1:index + 2]
                index += 1
        elif SOURCE_FILE_RE.search(word):
            scripts.append(word)
        index += 1
    return texts, scripts


def heredoc_bodies(command):
    """(the text of the commands that read the heredoc, its body) for each
    heredoc in `command`, in order: the command the operator belongs to,
    with any command substitution it sits in (`python3 -c "$(cat <<'PY'`),
    and a command the heredoc's own command pipes to on the same line
    (`cat <<'PY' | python3 -`). A body is never searched for heredocs of its
    own: a note that shows an example heredoc is data."""
    lines = command.split("\n")
    index = 0
    while index < len(lines):
        line = lines[index]
        index += 1
        for match in HEREDOC_RE.finditer(line):
            readers = re.split(r"&&|\|\||[;&|]", line[:match.start()])[-1]
            piped = re.match(r"[^;&|]*\|(?!\|)([^;&|]*)", line[match.end():])
            if piped:
                readers += "\n" + piped.group(1)
            body = []
            while index < len(lines) and lines[index].strip() != match.group(2):
                body.append(lines[index])
                index += 1
            index += 1
            yield readers, "\n".join(body)


def source_verdict(path, cwd, seen):
    """The denial reason for another language's source file a command runs;
    "missing" when it does not exist."""
    full = os.path.expanduser(path)
    if "$" in path or "`" in path or (not os.path.isabs(full) and not cwd):
        return None
    full = os.path.realpath(os.path.join(cwd or "", full))
    if full in seen:
        return None
    if not os.path.exists(full):
        return "missing"
    if not os.path.isfile(full) or guard_source(full, GUARD_CHECKOUT):
        return None
    try:
        with open(full, "rb") as handle:
            data = handle.read(SCRIPT_MAX_BYTES)
    except OSError:
        return None
    seen[full] = len(data)
    if repository_script(full):
        return None
    found = terminator_literals(data.decode("utf-8", "replace"), full)
    return found and (f"Blocked: the program {os.path.basename(path)} would run `{found[0]}`.\n\n"
                      f"It signals a process group or chooses its targets by name or pattern."
                      f"{SIGNAL_RULE}")


def interpreter_verdict(command, commands, cwd, seen):
    def blocked(line):
        return (f"Blocked: `{line}`\n\nIt signals a process group, or every process "
                f"the user owns.{SIGNAL_RULE}")

    run = []  # the names of the scripts this command runs
    for record in commands:
        argv = record["argv"]
        if argv[0] == "fuser" and any(arg.startswith("-") and "k" in arg.lstrip("-") for arg in argv[1:]
                                      if not arg.startswith("--")):
            return (f"Blocked: `{' '.join(argv)}`\n\n`fuser -k` signals whatever its search "
                    f"finds.{SIGNAL_RULE}")
        target = run_target(argv)
        if target is None:
            continue
        texts, scripts = target
        for text in texts:
            found = group_signal_line(text)
            if found:
                return blocked(found)
        for script in scripts:
            run.append(os.path.basename(script))
            reason = source_verdict(script, cwd, seen)
            if reason and reason != "missing":
                return reason
    for readers, body in heredoc_bodies(command):
        consumers = []
        runs_script_string(readers, None, consumers)
        if (any(run_target(record["argv"]) is not None for record in consumers)
                or any(re.search(r"(?<![\w.-])" + re.escape(name) + r"(?![\w.-])", readers)
                       for name in run)):
            found = group_signal_line(body)
            if found:
                return blocked(found)
    return None


def command_verdict(command, cwd=None, depth=0, seen=None, typed=True, prompts=True):
    """The denial reason for a typed command or a script's text, or None.
    Text nested too deeply to read is refused, not passed."""
    try:
        return read_command(command, cwd, depth, seen, typed, prompts)
    except (TooDeep, RecursionError):
        return TOO_DEEP


def read_command(command, cwd, depth, seen, typed, prompts):
    """command_verdict()'s work.

    `prompts` selects the rule that exists only because Claude Code stops to
    ask the owner about a script string; Codex asks nothing, so its hook
    passes False. The unquoted-heredoc rule stays for both: it is what keeps
    a command inside a heredoc's substitution from running unread."""
    # The scripts read so far in this command, with the bytes read from each.
    seen = {} if seen is None else seen
    reason = check_command(command, typed, prompts)
    if reason:
        return reason
    for segment in split_segments(command):
        reason = check(segment, typed, heavy=False)
        if reason:
            return reason
    # The heavy rule, with literal message text blanked first
    # (see blank_literal_messages); everything else as typed.
    for segment in split_segments(blank_literal_messages(command)):
        reason = check(segment, typed, others=False)
        if reason:
            return reason
    scripts, commands = [], []
    if typed:
        runs_script_string(command, scripts, commands)
    else:
        walk_script(command, scripts, commands)
    reason = (privileged_verdict(commands) or signal_verdict(commands) or rerun_verdict(commands)
              or interpreter_verdict(command, commands, cwd, seen))
    if reason:
        return reason
    if typed and declared_entry(command):
        scripts = []
    for path, kind in scripts:
        reason = script_verdict(path, kind, cwd, depth, seen)
        if reason:
            return reason
    return wait_verdict(commands) if typed else None


# The client gives the hook ten seconds, and the supervisor forwards a
# denial only from a hook that finished within that (supervisor.py). A
# refusal that arrives late is no refusal: rounds 9 to 12 of the review of
# #271 each found an input slow enough to miss it. So the reading stops at
# this many seconds and the call is refused instead. Ordinary commands take
# milliseconds; a 4 MB script takes about three seconds.
HOOK_BUDGET_SECONDS = 7.0
TOO_SLOW = ("Blocked: this took the command guard too long to read, so it cannot be judged in "
            "time. Write it more plainly, or split it.")


class TooSlow(Exception):
    """The reading ran past HOOK_BUDGET_SECONDS."""


def answer(payload, options, budget=HOOK_BUDGET_SECONDS):
    """The denial reason for a hook payload, or None. Any failure while
    reading, and running out of time, is a refusal: a hook that raises or
    answers late lets the tool call run, so a defect here would be a hole."""
    tool_input = payload.get("tool_input")
    if not isinstance(tool_input, dict):
        return None
    cwd = payload.get("cwd")
    cwd = cwd if isinstance(cwd, str) else None
    tool_name = payload.get("tool_name")

    # The timer fires once, and its handler raises once, so an expiry is a
    # single TooSlow. It can land anywhere from the arming of the timer to
    # its disarming, the inner `finally` included (a thirteenth-pass
    # finding), and the outer `try` catches it in every one of those places.
    pending = [True]

    def expired(_signum, _frame):
        if pending[0]:
            pending[0] = False
            raise TooSlow

    def read():
        global GUARD_CHECKOUT
        GUARD_CHECKOUT = options.get("--nix-config")
        if isinstance(tool_name, str) and tool_name in EDIT_TOOLS:
            return edit_verdict(tool_input, cwd, options.get("--nix-config"))
        command = tool_input.get("command")
        if not isinstance(command, str) or not command:
            return None
        return command_verdict(command, cwd, prompts=options.get("--client") != "codex")

    previous = signal.signal(signal.SIGALRM, expired)
    try:
        try:
            signal.setitimer(signal.ITIMER_REAL, budget)
            return read()
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
            pending[0] = False
    except TooSlow:
        return TOO_SLOW
    except Exception as error:
        return (f"Blocked: the command guard failed while reading this ({type(error).__name__}), "
                "so it cannot be judged. Write it more plainly, and report the failure.")
    finally:
        signal.signal(signal.SIGALRM, previous)


def main():
    try:
        payload = json.load(sys.stdin)
    except Exception:
        sys.exit(0)

    if not isinstance(payload, dict):
        sys.exit(0)
    # `--client codex` and `--nix-config CHECKOUT`, each optional, as
    # ai/hooks/default.nix declares them. Anything else keeps the defaults,
    # which are the stricter ones.
    reason = answer(payload, dict(zip(sys.argv[1::2], sys.argv[2::2])))
    if reason:
        deny(reason)

    sys.exit(0)


if __name__ == "__main__":
    main()
