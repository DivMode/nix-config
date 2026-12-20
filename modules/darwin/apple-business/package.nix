{
  lib,
  pkgs,
  item,
  log,
  connectEnv,
  manageOrganizationDefaults,
  travelSerial,
  bootstrapSha256,
  dropBootstrap,
  bootstrapItem,
  enrollment,
  warpItem,
  launcherItem,
  travelPrivacy,
  missing,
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
      bootstrapSha256
      profiles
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
  fieldReader =
    reference: fields:
    shell.writeShellScript "apple-business-field" ''
      case "$1" in
        ${lib.concatStringsSep "\n" (
          lib.mapAttrsToList (key: ref: ''
            ${key}) field=${lib.escapeShellArg (toString ref)} ;;
          '') fields
        )}
        *) field=${lib.escapeShellArg (toString reference)}"/$1" ;;
      esac
      exec ${pkgs.python3}/bin/python3 -I ${../../../scripts}/onepassword-connect-read.py \
        ${lib.escapeShellArg connectEnv} "$field"
    '';
  reader = reference: fieldReader reference { };
  bootstrapReader = fieldReader bootstrapItem {
    ConnectFallbackClientId = enrollment.connectFallbackClientIdReference;
    ConnectFallbackClientSecret = enrollment.connectFallbackClientSecretReference;
  };
  profiles = import ./profiles.nix {
    inherit lib pkgs;
  };
  # Keep OpenTofu's init metadata private and ephemeral. If an interrupted
  # run or a failed move leaves unsaved state here, preserve it and stop.
  run = ''
    if [[ -z "$AB_SERIAL" ]]; then
      echo "WARNING: appleBusiness.travelSerial is unset. The travel blueprint has no device." >&2
    fi
    if [[ -n "$AB_MISSING" ]]; then
      echo "Apple Business cannot sync. Missing host settings: $AB_MISSING" >&2
      exit 1
    fi
    if [[ -n "$AB_BOOTSTRAP_READER" ]]; then
      (
        source ${../../../scripts/bootstrap.sh}
        validate_endpoints "$AB_CONNECT_HOST" "$AB_FALLBACK_HOST"
      )
    fi
    # Match the private state directory's ownership and repair permissions
    # on existing diagnostic logs before writing.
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
    # install-agent.rs pins a leaf fingerprint generated separately on each
    # machine. Render the mini's requirement from its public certificate.
    fingerprint=$("$AB_LAUNCHER_READER" certificate | ${pkgs.openssl}/bin/openssl x509 -noout -sha1 -fingerprint)
    fingerprint=''${fingerprint#*=}
    fingerprint=''${fingerprint//:/}
    [[ $fingerprint =~ ^[0-9A-Fa-f]{40}$ ]] || { echo "Invalid launcher fingerprint" >&2; exit 1; }
    export AB_PROFILE="$TMPDIR/privacy.mobileconfig"
    ${pkgs.gnused}/bin/sed "s/@REQUIREMENT@/identifier \"${travelPrivacy.identifier}\" and certificate leaf = H\"''${fingerprint,,}\"/g" \
      "$AB_PRIVACY_TEMPLATE" > "$AB_PROFILE"
    if ! ${lib.getExe runner} "$@" 2>>"$AB_LOG"; then
      echo "Apple Business command failed, see $AB_LOG" >&2
      exit 1
    fi
  '';
in
shell.writeShellApplication {
  name = "nix-config-apple-business";
  inheritPath = false;
  extraShellCheckFlags = [ "--external-sources" ];
  runtimeInputs = [ pkgs.coreutils ];
  runtimeEnv = {
    AB_TOFU = lib.getExe tofu;
    AB_PROVIDER = toString provider;
    AB_LOG = log;
    AB_MISSING = lib.concatStringsSep ", " missing;
    AB_READER = toString (reader item);
    AB_SERIAL = if travelSerial == null then "" else travelSerial;
    AB_BOOTSTRAP_READER = if dropBootstrap then "" else toString bootstrapReader;
    AB_CONNECT_HOST = toString (enrollment.connectHost or null);
    AB_FALLBACK_HOST = toString (enrollment.connectFallbackHost or null);
    AB_WARP_READER = toString (reader warpItem);
    AB_LAUNCHER_READER = toString (reader launcherItem);
    AB_BOOTSTRAP_TEMPLATE = toString profiles.bootstrap;
    AB_WARP_TEMPLATE = toString profiles.warp;
    AB_SCOPE = scope;
    AB_MAIN = toString main;
    AB_PRIVACY_TEMPLATE = toString travelPrivacy.profile;
  };
  passthru = {
    inherit
      main
      tofu
      run
      profiles
      travelPrivacy
      ;
  };
  text = ''
    export PATH="$PATH:/usr/sbin:/usr/bin:/bin"
    umask 077
    state=/private/var/lib/nix-apple-business
    install -d -o root -g wheel -m 0700 "$state"
    cd "$state"
    ${run}
  '';
}
