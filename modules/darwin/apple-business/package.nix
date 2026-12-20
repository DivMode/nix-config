{
  lib,
  pkgs,
  item,
  log,
  connectEnv,
  manageOrganizationDefaults,
}:
let
  shell = import ../../../lib/shell.nix { inherit pkgs; };
  provider = pkgs.callPackage ./provider.nix { };
  # pkgs/by-name/op/opentofu/provider-path-0_15.patch turns this into
  # init -plugin-dir, disabling registry discovery.
  tofu = pkgs.opentofu.withPlugins (_: [ provider ]);
  scope = "business.api";
  main = import ./configuration.nix {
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
      ${lib.escapeShellArg connectEnv} ${lib.escapeShellArg item}"/$1"
  '';
  # Keep OpenTofu's init metadata private and ephemeral. If an interrupted
  # run or a failed move leaves unsaved state here, preserve it and stop.
  run = ''
    # OpenTofu's last recovery copy can be on stderr. Match the root:wheel
    # state directory and repair existing log permissions before writing.
    : >> "$AB_LOG"
    chown --reference=. "$AB_LOG"
    chmod 0600 "$AB_LOG"
    for pending in "$PWD"/run.*/errored.tfstate; do
      if [[ -e "$pending" ]]; then
        echo "Unsaved state at $pending. Recover with tofu state push before retrying." >&2
        exit 1
      fi
    done
    TMPDIR=$(mktemp -d "$PWD/run.XXXXXXXX")
    export TMPDIR
    trap '[[ -e "$TMPDIR/errored.tfstate" ]] || rm -rf -- "$TMPDIR"' EXIT
    if ! ${lib.getExe runner} "$@" 2>>"$AB_LOG"; then
      echo "Apple Business command failed, see $AB_LOG" >&2
      exit 1
    fi
  '';
in
shell.writeShellApplication {
  name = "nix-config-apple-business";
  inheritPath = false;
  runtimeInputs = [ pkgs.coreutils ];
  runtimeEnv = {
    AB_TOFU = lib.getExe tofu;
    AB_PROVIDER = toString provider;
    AB_LOG = log;
    AB_READER = toString reader;
    AB_SCOPE = scope;
    AB_MAIN = toString main;
    AB_PROFILE = "/private/var/lib/nix-agent/signing/privacy.mobileconfig";
  };
  passthru = { inherit main tofu run; };
  text = ''
    export PATH="$PATH:/usr/sbin:/usr/bin:/bin"
    umask 077
    state=/private/var/lib/nix-apple-business
    install -d -o root -g wheel -m 0700 "$state"
    cd "$state"
    ${run}
  '';
}
