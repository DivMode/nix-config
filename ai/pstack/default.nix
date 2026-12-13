{ inputs, pkgs }:
let
  src = inputs.pstack-src;
  t3Src = inputs.t3-pstack-src;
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
  # pmwoz's T3 Code port, read on demand under T3. Its plugin registration
  # and hooks are left out: nothing here is registered or run. The contract
  # then checks the installed copy against cursor/plugins at pstack-src.
  t3Tree = pkgs.runCommand "t3-pstack-playbooks" { } ''
    mkdir "$out"
    shopt -s dotglob
    for entry in ${t3Src}/plugins/pstack/*; do
      case "''${entry##*/}" in
        hooks | .claude-plugin | .codex-plugin) ;;
        *) cp -R "$entry" "$out/" ;;
      esac
    done
    ${pkgs.lib.getExe contract} t3-check "$out" ${src} ${t3Src}/pins.json ${t3Src}/drift.json ${./t3-reviewed.json} ${src.rev}
  '';
}
