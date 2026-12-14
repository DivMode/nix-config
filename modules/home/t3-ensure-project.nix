# `t3-ensure-project`: onboard a GitHub repository into this Mac's T3 Code
# environment and launch one thread in it, without anyone adding a folder in
# T3's UI. Decision record: docs/adr/0001-t3-repository-onboarding.md.
# Operating guide: docs/operations/t3-repository-onboarding.md.
#
# It drives only supported interfaces: git with the user's existing
# credentials (the Connect-backed transport declared in default.nix), and
# T3's own CLI (`t3 project add`, `t3 thread list`, `t3 thread start`). It
# writes nothing into T3's database, keeps its launch ledger and locks under
# the XDG state directory, and runs no service: it is a command agents call.
{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  program = pkgs.rustPlatform.buildRustPackage {
    pname = "t3-ensure-project";
    version = "0.1.0";
    src = ./t3-ensure-project;
    cargoLock.lockFile = ./t3-ensure-project/Cargo.lock;
    # The clone tests run real git against local repositories.
    nativeCheckInputs = [ pkgs.git ];
    meta.mainProgram = "t3-ensure-project";
  };
  # The folder that holds every checkout, the same value modules/darwin/t3code.nix
  # gives T3 as addProjectBaseDirectory: both derive it from the nix-config
  # checkout in local.nix.
  developer = builtins.dirOf local.projects.nixconfig;
in
lib.mkIf (local.projects or { } ? nixconfig) {
  home.packages = [
    (shell.writeShellApplication {
      name = "t3-ensure-project";
      runtimeInputs = [ config.programs.git.package ];
      text = ''
        if [ "''${1-}" = ensure ]; then
          shift
          exec ${lib.getExe program} ensure \
            --developer-root ${lib.escapeShellArg developer} \
            --state-dir "${config.xdg.stateHome}/t3-ensure-project" \
            "$@"
        fi
        exec ${lib.getExe program} "$@"
      '';
    })
  ];
}
