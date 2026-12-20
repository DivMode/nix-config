{
  lib,
  pkgs,
  item ? null,
  connectEnv,
  manageOrganizationDefaults ? false,
}:
let
  shell = import ../../../lib/shell.nix { inherit pkgs; };
  provider = pkgs.callPackage ./provider.nix { };
  # pkgs/by-name/op/opentofu/provider-path-0_15.patch turns this into
  # init -plugin-dir, disabling registry discovery.
  tofu = pkgs.opentofu.withPlugins (_: [ provider ]);
  scope = "business.api";
  testOnly = item == null;
  configs = import ./configuration.nix {
    inherit
      lib
      pkgs
      provider
      scope
      manageOrganizationDefaults
      ;
  };
  runner = pkgs.rustPlatform.buildRustPackage {
    pname = "apple-business-sync";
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
    meta.mainProgram = "apple-business-sync";
  };
  reader = shell.writeShellScript "apple-business-field" ''
    exec ${pkgs.python3}/bin/python3 -I ${../../../scripts}/onepassword-connect-read.py \
      ${lib.escapeShellArg connectEnv} ${
        if testOnly then ''"$AB_ITEM"'' else lib.escapeShellArg item
      }"/$1"
  '';
  # Keep OpenTofu's init metadata private and ephemeral. If an interrupted
  # run or a failed move leaves unsaved state here, preserve it and stop.
  run = ''
    for pending in "$PWD"/run.*/errored.tfstate; do
      if [[ -e "$pending" ]]; then
        echo "Unsaved state at $pending. Recover with tofu state push before retrying." >&2
        exit 1
      fi
    done
    TMPDIR=$(mktemp -d "$PWD/run.XXXXXXXX")
    export TMPDIR
    trap '[[ -e "$TMPDIR/errored.tfstate" ]] || rm -rf -- "$TMPDIR"' EXIT
    ${lib.getExe runner} "$@"
  '';
in
shell.writeShellApplication {
  name = if testOnly then "apple-business-test" else "nix-config-apple-business";
  inheritPath = false;
  runtimeInputs = [ pkgs.coreutils ];
  runtimeEnv = {
    AB_TOFU = lib.getExe tofu;
    AB_PROVIDER = toString provider;
    AB_PROBE = toString configs.probe;
    AB_READER = toString reader;
    AB_SCOPE = scope;
  }
  // lib.optionalAttrs (!testOnly) {
    AB_MAIN = toString configs.main;
    AB_PROFILE = "/private/var/lib/nix-agent/signing/privacy.mobileconfig";
  };
  passthru = { inherit configs tofu run; };
  text = ''
    export PATH="$PATH:/usr/sbin:/usr/bin:/bin"
    umask 077
  ''
  + (
    if testOnly then
      ''
        if [[ $# != 4 || ( $1 != apply && $1 != destroy ) ]]; then
          echo "usage: apple-business-test apply|destroy PROFILE STATE_DIR op://VAULT/ITEM" >&2
          exit 2
        fi
        state=$3
        if [[ ! -d $state || ! -O $state || -L $state || $(stat -c %a -- "$state") != 700 ]]; then
          echo "use a dedicated mode-0700 state directory owned by the caller" >&2
          exit 2
        fi
        export AB_ITEM="$4"
        profile=$(realpath -e -- "$2")
        set -- "test-$1" "$profile"
      ''
    else
      ''
        state=/private/var/lib/nix-apple-business
        install -d -o root -g wheel -m 0700 "$state"
      ''
  )
  + ''
    cd "$state"
    ${run}
  '';
}
