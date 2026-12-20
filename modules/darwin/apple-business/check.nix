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
    [[ $(<backend) == "-backend-config=path=''${PWD%/*}/terraform.tfstate" ]]
    [[ $1 == apply && $TF_VAR_serial == FIXTURE ]]
    if [[ -e ../create-error ]]; then
      echo 'axm_configuration.privacy: Creating...'
      echo 'Failed to read Configuration' >&2
      exit 1
    fi
    if [[ -e ../write-error ]]; then
      echo 'partial' > errored.tfstate
      echo '{"version":4,"serial":7,"resources":[]}' >&2
      echo "Failed to save state $AXM_PRIVATE_KEY" >&2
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
    work=$(mktemp -d)
    cp ${app.main} "$work/main.tf.json"
    cp ${./guard.tftest.hcl} "$work/guard.tftest.hcl"
    ${lib.getExe app.tofu} -chdir="$work" init -input=false -no-color
    ${lib.getExe app.tofu} -chdir="$work" validate -no-color
    ${lib.getExe app.tofu} -chdir="$work" test -no-color
    jq -e '.provider.axm == {"scope":"business.api"}' ${app.main}
    # The mock provider invents empty sets for omitted computed attributes.
    # Only explicit empty sets clear recipients on import.
    jq -e '.resource | has("axm_default_device_assignment") and
      (.axm_blueprint.mac | .user_ids == [] and .user_group_ids == [])' ${app.main}
    if grep -qE 'FixtureItem|AXM_(CLIENT_ID|KEY_ID|PRIVATE_KEY)|BEGIN PRIVATE KEY' \
        ${script} ${lib.getExe app} ${app.main}; then
      echo "Apple Business credentials must be loaded only at runtime" >&2
      exit 1
    fi

    export AB_TOFU=${tofu} AB_READER=${reader} AB_SCOPE=business.api
    export AB_MAIN=${app.main} AB_LOG="$PWD/log" AB_PROFILE="$PWD/profile" AB_PROVIDER=provider
    export SYNC_NAME=nix-apple-business
    bash ${./sync-test.sh} ${../mdm/sync-gate.sh} ${sync}
    touch "$out"
  ''
