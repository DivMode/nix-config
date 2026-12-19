# The release service and its client (../release-socket.nix). The checkPhase
# runs the protocol tests against real sockets, a real Git origin and real
# child processes, so it needs Git.
{
  lib,
  rustPlatform,
  git,
}:
rustPlatform.buildRustPackage {
  pname = "release-socket";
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
  nativeCheckInputs = [ git ];
  meta.mainProgram = "release-socket";
}
