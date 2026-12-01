{
  lib,
  pkgs,
}:
let
  pin = (lib.importJSON ./agentdeck-pin.json).daemon;
  pnpm = pkgs.pnpm_11.override { nodejs-slim = pkgs.nodejs-slim_24; };
in
pkgs.stdenvNoCC.mkDerivation (finalAttrs: {
  pname = "agentdeck";
  version = lib.removePrefix "npm-v" pin.tag;
  src = pkgs.fetchurl {
    name = "agentdeck-${pin.tag}.tar.gz";
    url = "https://codeload.github.com/puritysb/AgentDeck/tar.gz/refs/tags/${pin.tag}";
    inherit (pin) hash;
  };

  nativeBuildInputs = [
    pkgs.nodejs_24
    pnpm
    pkgs.pnpmConfigHook
  ];
  pnpmWorkspaces = [
    "@agentdeck/bridge..."
    # bridge's build script bundles the relay runtime with esbuild.
    "@agentdeck/dot-relay"
  ];
  pnpmDeps = pkgs.fetchPnpmDeps {
    pname = "${finalAttrs.pname}-${finalAttrs.version}";
    inherit (finalAttrs) src pnpmWorkspaces;
    inherit pnpm;
    fetcherVersion = 5;
    hash = pin.pnpmDepsHash;
  };

  buildPhase = ''
    runHook preBuild
    pnpm --filter '@agentdeck/bridge...' -r build
    runHook postBuild
  '';

  installPhase = ''
    runHook preInstall
    # The compiler needs types from optional packages. Drop their direct
    # edges after compilation, keeping the lock's resolutions for deployment
    # and the optional prebuilds required by sharp and resvg.
    node <<'JS'
    const fs = require('node:fs');
    const yaml = require('./hooks/node_modules/yaml');
    const manifestPath = 'bridge/package.json';
    const lockPath = 'pnpm-lock.yaml';
    const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
    const lock = yaml.parseDocument(fs.readFileSync(lockPath, 'utf8'));
    const excluded = new Set(['better-sqlite3', 'node-pty', 'serialport']);
    for (const name of Object.keys(manifest.optionalDependencies ?? {})) {
      if (excluded.has(name) || name.startsWith('@picovoice/') || name.startsWith('@serialport/')) {
        delete manifest.optionalDependencies[name];
        lock.deleteIn(['importers', 'bridge', 'optionalDependencies', name]);
      }
    }
    fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2));
    fs.writeFileSync(lockPath, lock.toString());
    JS
    pnpm --filter @agentdeck/bridge deploy --prod --offline --ignore-scripts "$PWD/agentdeck-deploy"
    mkdir -p "$out/lib"
    mv agentdeck-deploy "$out/lib/agentdeck"
    install -Dm444 LICENSE "$out/share/licenses/agentdeck/LICENSE"
    runHook postInstall
  '';

  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck
    if [[ -n "$(find "$out" \( -name better-sqlite3 -o -name node-pty -o -name serialport \
        -o -name @serialport -o -name @picovoice \) -print -quit)" ]]; then
      echo "AgentDeck deploy included an excluded native dependency" >&2
      exit 1
    fi
    cd "$out/lib/agentdeck"
    node -e 'require("sharp"); require("@resvg/resvg-js")'
    node dist/cli.js --version
    runHook postInstallCheck
  '';
})
