# Official Nix installer shell-file handoff

## Why a fresh Mac can report unrecognized bashrc and zshrc

`bootstrap.sh` uses the current official multi-user Nix installer, which adds a
hook to `/etc/bashrc` and `/etc/zshrc`. nix-darwin replaces those files only
when it recognizes their exact contents by SHA-256 hash; otherwise its `checks`
phase stops before activation. nix-darwin 26.11 knows the stock Apple files with
the current installer's hook (`knownSha256Hashes` in its
`modules/programs/bash/default.nix` and `modules/programs/zsh/default.nix`), so
this configuration adds no hashes of its own. An individual Mac's exact cause
still needs its file hashes; the error alone cannot prove what those files
contain.

No host files are read during evaluation, no overwrite check is disabled, and no
pre-activation script moves arbitrary files out of the way. Home Manager's
home-directory collision policy is unchanged.

During normal activation, nix-darwin renames recognized originals to
`/etc/bashrc.before-nix-darwin` and `/etc/zshrc.before-nix-darwin`, then installs
its managed links. These backups are not merged into the generated shell
configuration. Retain any already-existing backups separately before a repeated
takeover. Already-managed links continue through nix-darwin's existing
idempotent path.

## One command, including after an interrupted setup

Run the same command in Terminal as your normal macOS user:

```sh
curl -fsSL https://raw.githubusercontent.com/DivMode/nix-config/main/scripts/bootstrap.sh | bash -s -- --repository https://github.com/DivMode/nix-config.git
```

After the first switch the Mac remembers its host. If setup stopped before
that, append `--host example-mac` (or `travel-mac` on the Mac mini): a Mac
with no nix-darwin system yet must name its host.

The external Data drive must be mounted and the Connect server reachable.
Bootstrap skips installed Command Line Tools and Nix, updates the existing
checkout over public HTTPS, and runs the setup wizard. No GitHub login, manual
fetch, or branch switch is needed. A clean checkout on an already-merged branch
(including this fix branch) automatically returns to `main`. Bootstrap refuses
uncommitted tracked edits or unmerged commits, including a divergent local
`main`; it never resets, deletes, or automatically stashes your work.

The wizard reuses `~/.config/op/connect.env` when its saved URL and token pass
the authenticated Connect check, and keeps a complete `local.nix` matching this
Mac. The shell-file error happens after both steps, so a normal retry does not
ask for those values again. Missing or invalid credentials, or an unreachable
Connect server, currently cause the wizard to ask for the URL/token again.
The macOS administrator password may still be requested by `sudo`; that is not
a Connect or 1Password login, and it is not stored by this repository.

Resume means rechecking and reconciling the current state, not jumping to a
saved line number. Validation, builds, and activation run again, reusing
available Nix build results. Previously completed installation steps and saved
identity are not wiped. For incomplete first setup, use this bootstrap rather
than `scripts/rebuild.sh`, which assumes nix-darwin is already installed.

## Still-unrecognized contents

Do not delete or blindly rename the two files. If the error remains, read their
hashes first:

```sh
shasum -a 256 /etc/bashrc /etc/zshrc
```

A different hash means different bytes: inspect those files locally before
adding a narrowly reviewed hash or moving important settings into the Nix
configuration. Do not add a hash obtained from a host without reviewing its
contents, and do not commit private shell contents or credentials.
