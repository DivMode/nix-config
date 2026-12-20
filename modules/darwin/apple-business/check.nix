{
  pkgs,
  mkDarwin,
  identity,
}:
let
  inherit (pkgs) lib;
  shell = import ../../../lib/shell.nix { inherit pkgs; };
  example = import ../../../local.example.nix;
  item = "op://ExampleVault/FixtureItem";
  activation =
    host: reference:
    let
      settings = if host == "travel-mac" then identity.forTravel example else example;
    in
    (mkDarwin host (
      settings
      // {
        system = pkgs.stdenv.hostPlatform.system;
        onePassword = settings.onePassword // {
          appleBusinessApiReference = reference;
        };
      }
    )).config;
  travel = activation "travel-mac" item;
  post = config: config.system.activationScripts.postActivation.text;
  enabled = config: lib.hasInfix "nix-config-apple-business sync" (post config);
  app = travel.system.build.apple-business;
  script = pkgs.writeText "travel-post-activation" (
    builtins.unsafeDiscardStringContext (post travel)
  );

  # Only the external boundaries are stand-ins. Run the packaged sync and
  # temporary directory cleanup, including the real end-of-rebuild gate.
  sync = shell.writeShellScript "sync" ''
    set -eu
    umask 077
    ${app.run}
  '';
  ioreg = shell.writeShellScriptBin "ioreg" ''
    echo '"IOPlatformSerialNumber" = "FIXTURE"'
  '';
  reader = shell.writeShellScript "read-field" ''
    printf 'fixture-%s' "$1"
  '';
  tofu = shell.writeShellScript "tofu" ''
    set -eu
    echo "$1" >> ../calls
    if [[ $1 == init ]]; then
      [[ -z ''${AXM_PRIVATE_KEY+x} ]]
      echo "$4" > backend
      exit
    fi
    [[ $AXM_CLIENT_ID == fixture-client_id && $AXM_KEY_ID == fixture-key_id ]]
    [[ $AXM_PRIVATE_KEY == fixture-private_key && $AXM_SCOPE == business.api ]]
    [[ $* != *fixture-* ]]
    echo "simulated metadata" > "$TMPDIR/metadata"
    if [[ $TF_VAR_profile == */probe ]]; then
      [[ $(<backend) == "-backend-config=path=''${PWD%/*}/test.tfstate" && -z ''${TF_VAR_serial+x} ]]
      [[ $1 == apply || $1 == destroy ]]
      exit
    fi
    [[ $(<backend) == "-backend-config=path=''${PWD%/*}/terraform.tfstate" ]]
    [[ $1 == apply && $TF_VAR_serial == FIXTURE ]]
    if [[ -e ../write-error ]]; then
      echo 'unsaved changes' > errored.tfstate
      exit 1
    fi
    if [[ -e ../fail ]]; then
      echo "apply refused $AXM_PRIVATE_KEY" >&2
      exit 3
    fi
    echo '{}' > ../terraform.tfstate
  '';
in
assert lib.assertMsg (
  enabled travel
  && !(enabled (activation "example-mac" item))
  && !(enabled (activation "travel-mac" null))
) "Only a configured travel Mac should synchronize Apple Business";
pkgs.runCommand "apple-business-check"
  {
    nativeBuildInputs = [
      pkgs.jq
      ioreg
    ];
  }
  ''
    export HOME="$PWD" HTTP_PROXY=http://127.0.0.1:0 HTTPS_PROXY=http://127.0.0.1:0
    for config in ${app.configs.main} ${app.configs.probe}; do
      work=$(mktemp -d)
      cp "$config" "$work/main.tf.json"
      ${lib.getExe app.tofu} -chdir="$work" init -input=false -no-color
      ${lib.getExe app.tofu} -chdir="$work" validate -no-color
      if [[ "$config" == ${app.configs.main} ]]; then
        cp ${./guard.tftest.hcl} "$work/guard.tftest.hcl"
        ${lib.getExe app.tofu} -chdir="$work" test -no-color
      fi
      jq -e '.provider.axm == {"scope":"business.api"}' "$config"
    done
    jq -e '.resource | has("axm_default_device_assignment") and has("axm_blueprint")' ${app.configs.main}
    jq -e '(.resource | keys) == ["axm_configuration"] and (has("data") | not)' ${app.configs.probe}
    if grep -qE 'FixtureItem|AXM_(CLIENT_ID|KEY_ID|PRIVATE_KEY)|BEGIN PRIVATE KEY' \
        ${script} ${lib.getExe app} ${app.configs.main} ${app.configs.probe}; then
      echo "Apple Business credentials must be loaded only at runtime" >&2
      exit 1
    fi

    export AB_TOFU=${tofu} AB_READER=${reader} AB_SCOPE=business.api
    export AB_MAIN=${app.configs.main} AB_PROBE=${app.configs.probe} AB_PROFILE="$PWD/profile" AB_PROVIDER=provider
    export SYNC_NAME=nix-apple-business
    bash ${./sync-test.sh} ${../mdm/sync-gate.sh} ${sync}
    touch "$out"
  ''
