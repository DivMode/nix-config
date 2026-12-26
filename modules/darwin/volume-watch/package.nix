# The external drive's watch and its status command (../volume-watch.nix). The
# checkPhase runs the real program against files and pipes in the build's own
# directory, never against a drive.
{ lib, rustPlatform }:
rustPlatform.buildRustPackage {
  pname = "volume-watch";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
      ./tests
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  meta.mainProgram = "volume-watch";
}
