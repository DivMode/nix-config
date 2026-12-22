{ lib, rustPlatform }:
rustPlatform.buildRustPackage {
  pname = "nix-agent-launcher";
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
  # The SDK adds libiconv even though the launcher uses no symbols from it
  # (nm -um). Hardened runtime rejects that store dylib at load time with
  # "mapping process and mapped file (non-platform) have different Team IDs".
  env.RUSTFLAGS = "-C link-arg=-Wl,-dead_strip_dylibs";
  # The signing identifier the privacy profile names.
  passthru.identifier = "org.nix-config.agent-launcher";
  meta.mainProgram = "nix-agent-launcher";
}
