# The G502 X LIGHTSPEED runs from onboard memory. G HUB was removed, so this
# provides the CLI for changing the default DPI stored in the mouse profile.
# See docs/research/2026-12-01-g502-lightspeed-receiver-empty-reports.md.
{ inputs, pkgs, ... }:
{
  home.packages = [ (import ../../lib/programs.nix { inherit inputs pkgs; }).g502-onboard ];
}
