{ inputs, pkgs }:
let
  src = inputs.pstack-src;
  contract = pkgs.rustPlatform.buildRustPackage {
    pname = "pstack-contract";
    version = "0.1.0";
    src = ./contract;
    cargoLock.lockFile = ./contract/Cargo.lock;
    meta.mainProgram = "pstack-contract";
  };
in
{
  inherit contract;
  tree = pkgs.runCommand "pstack-playbooks" { } ''
    tree=${src}/harness/pstack/claude-code
    ${pkgs.lib.getExe contract} check "$tree" ${../skills/pstack/SKILL.md} ${./reviewed.json} ${src.rev}
    cp -R "$tree" "$out"
  '';
}
