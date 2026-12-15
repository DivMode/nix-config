{ inputs, pkgs }:
let
  src = inputs.pstack-src;
  t3Src = inputs.t3-pstack-src;
  # pingdotgg/t3code v0.1.16. Fetch only the two reviewed text files.
  upstream = "https://raw.githubusercontent.com/pingdotgg/t3code/64fe9a63cd58b36bf61ef950796c1a2f7fcfcbff";
  workflowSkill = pkgs.fetchurl {
    url = "${upstream}/skills/t3-workflows/SKILL.md";
    hash = "sha256-L1C7N0JwsCIjnLyWHVGHO3tWc8s/SG/9sfTSSyVZ94Y=";
  };
  workflowLicense = pkgs.fetchurl {
    url = "${upstream}/LICENSE";
    hash = "sha256-k12PKvDHA/nDlRfuV8xJMLGdAtUzvpMLY/DoL5NhS0M=";
  };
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
  # One immutable directory. Never combine a newly enabled engine with other definitions.
  workflows = pkgs.runCommand "t3-workflows" { } ''
    mkdir "$out"
    substitute ${./gate-evidence.ts} "$out/gate-evidence.ts" \
      --replace-fail '@verifier@' '${contract}/bin/gate-evidence'
  '';
  references = pkgs.runCommand "t3-references" { } ''
    mkdir -p "$out/tstack" "$out/t3-workflows"
    cp ${workflowSkill} "$out/t3-workflows/SKILL.md"
    cp ${workflowLicense} "$out/t3-workflows/LICENSE"
    cp ${inputs.tstack-src}/LICENSE "$out/tstack/LICENSE"
    for skill in takeover catch-up modernize babysit-pr file-pr full-stop full-send council; do
      file=${inputs.tstack-src}/skills/$skill/SKILL.md
      test -s "$file" && test ! -L "$file" || exit 1
      install -Dm444 "$file" "$out/tstack/$skill/SKILL.md"
    done
  '';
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
