{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "t3-service-handoff";
  version = "0.1.0";
  src = ./.;
  cargoLock.lockFile = ./Cargo.lock;
  meta.mainProgram = "t3-service-handoff";
}
