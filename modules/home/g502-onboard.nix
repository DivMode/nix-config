# The G502 X LIGHTSPEED runs from onboard memory. G HUB was removed, so this
# provides the CLI for changing the default DPI stored in the mouse profile.
# See docs/research/2026-12-01-g502-lightspeed-receiver-empty-reports.md.
{ pkgs, ... }:
{
  home.packages = [
    (pkgs.rustPlatform.buildRustPackage {
      pname = "g502-onboard";
      version = "0.1.0";
      src = ./g502-onboard;
      cargoLock.lockFile = ./g502-onboard/Cargo.lock;
      meta.mainProgram = "g502-onboard";
    })
  ];
}
