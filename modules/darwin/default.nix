{ lib, pkgs, ... }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  revision = builtins.getEnv "NIX_CONFIG_REVISION";
in
{
  imports = [
    ./activation-guard.nix
    ./adobe-updates.nix
    ./agent-hooks.nix
    ./agent-launcher.nix
    ./apple-business
    ./askpass.nix
    ./authorization-rights.nix
    ./chrome.nix
    ./computer-use.nix
    ./dock.nix
    ./download-marks.nix
    ./firewall.nix
    ./fonts.nix
    ./fseventsd-guard.nix
    ./github-ssh.nix
    ./home-vpn.nix
    ./homebrew.nix
    ./job-names.nix
    ./karabiner.nix
    ./launchd-ports-guard.nix
    ./launchd-store.nix
    ./location.nix
    ./log-rotation.nix
    ./membrake.nix
    ./macos-defaults.nix
    ./nix.nix
    ./periodic-jobs.nix
    ./power.nix
    ./spotlight.nix
    ./sysv-shm.nix
    ./sudo.nix
    ./t3code.nix
    ./universal-control.nix
    ./volume-watch.nix
    ./xcode.nix
  ];

  programs.zsh.enable = true;

  # Win over the stock Bash added by nix-darwin's programs.bash.
  environment.systemPackages = [ (lib.hiPrio shell.bashInteractive) ];

  # rebuild.sh supplies this because path: flakes have no Git revision metadata.
  system.configurationRevision = if revision == "" then null else revision;

  # Bump only after reviewing nix-darwin release notes. This is not macOS's version.
  system.stateVersion = 6;
}
