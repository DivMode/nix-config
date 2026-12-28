# The reader and window of the setup package (../default.nix), and the checklist
# that follows them on a travel Mac (../../modules/home/login-apps.nix).
{ lib, rustPlatform }:
rustPlatform.buildRustPackage {
  pname = "bootstrap-progress";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.lock
      ./Cargo.toml
      ./src
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  # The setup package runs before Nix exists. Drop the SDK's unused store libiconv.
  env.RUSTFLAGS = "-C link-arg=-Wl,-dead_strip_dylibs";
}
