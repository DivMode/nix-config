# membrake without the tests of its own repository, which checks them on every
# change. They depend on timing. On a test Mac that was busy with its first
# setup, 3 of 63 failed and stopped that setup (2026-12-23).
{ inputs, pkgs }:
inputs.membrake.packages.${pkgs.stdenv.hostPlatform.system}.default.overrideAttrs {
  doCheck = false;
}
