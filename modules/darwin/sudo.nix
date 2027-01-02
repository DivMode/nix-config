{ config, local, ... }:
{
  # Never manage /etc/sudo.conf, in any mode.
  #
  # It used to name an askpass helper, in ordinary generations only, so every
  # change between an ordinary and an unattended generation added or removed it.
  # macOS guards that file, from root too: on 2027-01-01 an ordinary rebuild on
  # top of an unattended one stopped at
  # `ln -s /etc/static/sudo.conf /etc/sudo.conf` behind a system administration
  # dialog.
  #
  # Nothing needs the file. sudo reads the helper in it only under -A, when
  # SUDO_ASKPASS is unset, and once the entry below is installed, no sudo here
  # may ask for a password: it passes by that entry or it fails.
  # scripts/rebuild.sh uses `sudo -n`, and ./homebrew.nix gives Homebrew's own
  # sudo a helper that always fails.
  assertions = [
    {
      assertion = !(config.environment.etc ? "sudo.conf");
      message = "Do not manage /etc/sudo.conf: macOS stops the activation with a dialog when it changes. See modules/darwin/sudo.nix.";
    }
  ];

  # Passwordless sudo, to root, for any command this account runs.
  #
  # scripts/rebuild.sh runs the system's guarded darwin-rebuild under
  # `sudo -n --preserve-env=...` (the original 2026-08-14 request: agent-driven
  # activation must not stall on a human at the machine). Homebrew, nested
  # inside that activation, runs every privileged cask step of its own --
  # /usr/sbin/installer for a pkg, and on uninstall or upgrade the vendor's
  # scripts, /bin/launchctl, /usr/sbin/pkgutil, /usr/bin/xargs over /bin/rm and
  # its cask/utils/rmdir.sh, and /bin/rm for a `delete:` stanza. Both callers
  # need SETENV: rebuild.sh passes --preserve-env, and Homebrew's
  # Library/Homebrew/system_command.rb#sudo_prefix always appends -E:
  #
  #   ["/usr/bin/sudo", "-u", "root", "-A", "-E", "--"]
  #
  # Why ALL, when 2026-08-31 deliberately named two binaries instead: that
  # scoped rule never worked, and no scoped rule can. Measured 2026-09-06 while
  # `nixup` upgraded karabiner-elements 16.2.0 -> 16.3.0:
  #
  #   /usr/bin/sudo -u root -A -E -- /usr/sbin/pkgutil --forget org.pqrs.Karabiner-DriverKit-VirtualHIDDevice
  #   sudo: sorry, you are not allowed to preserve the environment
  #
  # sudoers(5) refuses -E unless the matching entry carries the SETENV tag (ALL
  # implies it). The old `NOPASSWD: /usr/sbin/installer, /usr/sbin/pkgutil`
  # entry had no tag, so it matched, won as the last match over the admin
  # group's `(ALL) ALL`, and then rejected the call that the admin entry would
  # have allowed. It was worse than no rule: Homebrew had already run the
  # vendor's uninstall scripts, so the upgrade aborted with
  # Karabiner-Elements.app gone from /Applications and both pkg receipts still
  # registered, and the earlier steps had drawn the password dialog anyway
  # because the vendor scripts were never in the list. The 2026-08-31 commit's
  # "verified" was the sudoers file existing and 16.2.0 being installed -- an
  # install that had gone through the dialog, which is how the admin entry has
  # always behaved.
  #
  # Adding SETENV to that list would not have finished the job either. The
  # scripts under /Library/Application Support/org.pqrs are one cask's; every
  # cask with a sudo script adds a path, so an enumerated list prompts again on
  # the next one. And an entry for /usr/bin/xargs or /bin/rm as root IS an
  # immediate root primitive with no trail, which is exactly the property the
  # 2026-08-31 argument held against ALL. An honest list is ALL with a
  # maintenance burden.
  #
  # The trade, stated plainly: any process running as this account can become
  # root without a password. The account already could -- it edits the flake
  # and activated it under the NOPASSWD darwin-rebuild entry this replaces, and
  # the NOPASSWD /usr/sbin/installer entry took its payload from user-writable
  # /opt/homebrew/Caskroom. The password was a consent tap; the consent trail is
  # git, because the nix-only-guard hook forces every machine change through
  # this repository. The requirement that decided it, from the account's owner
  # on 2026-09-06: `nixup` must never ask for a password.
  #
  # A manual first switch can still prompt. The managed travel bootstrap
  # provides an expiring, UID-scoped rule until this one is installed.
  security.sudo.extraConfig = ''
    ${local.user} ALL=(root) NOPASSWD:SETENV: ALL
  '';
}
