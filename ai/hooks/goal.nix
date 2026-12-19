# `claude-goal`: the session goal's managed Stop hook (`claude-goal hook`,
# declared in ai/hooks/default.nix) and its command line, one Rust binary so
# the two cannot disagree. `cargo test` runs in the build: the blocking rules
# are checked every time the binary is.
{ pkgs }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
in
pkgs.rustPlatform.buildRustPackage {
  pname = "claude-goal";
  version = "0.1.0";
  src = ./goal;
  cargoLock.lockFile = ./goal/Cargo.lock;
  nativeCheckInputs = [
    shell.bash
    pkgs.git
    pkgs.jq
  ];
  CODEX_GUARD = ../codex-orchestrator/codex-guard.sh;
  meta.mainProgram = "claude-goal";
}
