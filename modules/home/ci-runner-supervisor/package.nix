# The one build of the CI runner supervisor, shared by the OrbStack VM runners
# (../ci-runner-vm.nix) and the native macOS slots
# (../../darwin/github-runners.nix).
{ lib, rustPlatform }:
rustPlatform.buildRustPackage {
  pname = "ci-runner-supervisor";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  meta.mainProgram = "ci-runner-supervisor";
}
