{ pkgs }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
in
shell.writeShellApplication {
  name = "codex-journal";
  runtimeInputs = [
    pkgs.jq
    pkgs.git
    pkgs.coreutils
  ];
  text = builtins.readFile ./codex-journal.sh;
}
