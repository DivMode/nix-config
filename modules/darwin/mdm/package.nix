{
  lib,
  openssl,
  rustPlatform,
}:
rustPlatform.buildRustPackage {
  pname = "nix-mdm";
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
  # Tests hash through the openssl CLI, as nix-mdm does at run time.
  nativeCheckInputs = [ openssl ];
  meta.mainProgram = "nix-mdm";
}
