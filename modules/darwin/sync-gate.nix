# One public timestamp per profile delivery channel. rebuild.sh checks every
# installed channel after the rest of the rebuild has finished.
{
  pkgs,
  name,
  stamp,
  log,
  command,
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  gate = shell.writeShellScript "nix-${name}-sync-gate" ''
    export SYNC_NAME=nix-${name}
    ${builtins.readFile ./mdm/sync-gate.sh}
  '';
in
{
  record = ''
    ${gate} record ${stamp} ${log} ${command}
  '';
  check = shell.writeShellScriptBin "nix-config-${name}-sync-check" ''
    exec ${gate} check ${stamp} ${log} "$@"
  '';
}
