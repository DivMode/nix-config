# OpenDeck is the open-source Stream Deck app chosen to drive the MK.2 in
# place of Elgato's app (#323). There is no Homebrew cask, and upstream ships
# an ad-hoc-signed bundle that is not notarized (src-tauri/tauri.conf.json,
# `"signingIdentity": "-"`). nixup moves the version and hash of that release
# archive in opendeck-pin.json. A read-only store path suits it: OpenDeck has
# no self-updater (v2.14.3 src-tauri/Cargo.toml lists no tauri-plugin-updater).
{ lib, pkgs, ... }:
let
  pin = lib.importJSON ./opendeck-pin.json;
  opendeck = pkgs.stdenvNoCC.mkDerivation {
    pname = "opendeck";
    inherit (pin) version;
    src = pkgs.fetchurl {
      url = "https://github.com/nekename/OpenDeck/releases/download/v${pin.version}/OpenDeck_aarch64.app.tar.gz";
      inherit (pin) hash;
    };

    sourceRoot = ".";
    dontConfigure = true;
    dontBuild = true;
    # Preserve the upstream signature by leaving every file in the bundle alone.
    dontFixup = true;

    installPhase = ''
      runHook preInstall
      mkdir -p "$out/Applications"
      cp -R OpenDeck.app "$out/Applications/"
      runHook postInstall
    '';

    meta.platforms = [ "aarch64-darwin" ];
  };
in
{
  home.packages = [ opendeck ];
}
