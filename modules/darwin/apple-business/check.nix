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
        appleBusiness.warpTeamIdentifier = "XXXXXXXXXX";
        onePassword = settings.onePassword // {
          appleBusinessApiReference = reference;
          travelBootstrapReference = item;
          travelWarpReference = item;
          travelLauncherReference = item;
        };
      }
    )).config;
  studio = activation "example-mac" item;
  post = config: config.system.activationScripts.postActivation.text;
  enabled = config: lib.hasInfix "nix-config-apple-business sync" (post config);
  app = studio.system.build.apple-business;
  script = pkgs.writeText "studio-post-activation" (
    builtins.unsafeDiscardStringContext (post studio)
  );

  # Only the external boundaries are stand-ins. Run the packaged sync and
  # temporary directory cleanup, including the real end-of-rebuild gate.
  sync = shell.writeShellScript "sync" ''
    set -euo pipefail
    umask 077
    ${app.run}
  '';
  reader = shell.writeShellScript "read-field" ''
    case $1 in
      VaultID|ItemID) printf '%026d' 1 ;;
      ConnectHost) printf 'https://example.invalid' ;;
      BootstrapToken) printf %s "$(<token)" ;;
      certificate) cat certificate.pem ;;
      auth_client_secret) printf %s "$(<warp-token)" ;;
      *) printf 'fixture-%s' "$1" ;;
    esac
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
    [[ $(<"$TF_VAR_profile") == *'certificate leaf = H"'* && $(<"$TF_VAR_profile") != *@REQUIREMENT@* ]]
    [[ $(<"$TF_VAR_warp") == *"$(<../warp-token)"* && $(<"$TF_VAR_warp") == *com.cloudflare.warp* ]]
    echo "diagnostic $(<../warp-token)" >&2
    if [[ -n $TF_VAR_bootstrap ]]; then
      [[ $(<"$TF_VAR_bootstrap") == *"$(<../token)"* ]]
      [[ $(<"$TF_VAR_bootstrap") == *com.apple.ManagedClient.preferences* ]]
      echo "diagnostic $(<../token)" >&2
    else
      [[ ! -e bootstrap.mobileconfig ]]
    fi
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
  enabled studio
  && !(enabled (activation "travel-mac" item))
  && !(enabled (activation "example-mac" null))
) "Only a configured Studio should synchronize Apple Business";
pkgs.runCommand "apple-business-check"
  {
    nativeBuildInputs = [
      pkgs.jq
      pkgs.openssl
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

    export AB_TOFU=${tofu} AB_READER=${reader} AB_SCOPE=business.api AB_MISSING=""
    openssl req -new -x509 -newkey rsa:2048 -noenc -quiet -days 1 \
      -subj '/CN=Disposable launcher test' -keyout /dev/null -out certificate.pem
    export AB_BOOTSTRAP_READER=${reader} AB_BOOTSTRAP_TEMPLATE=${app.profiles.bootstrap} AB_SERIAL=FIXTURE
    export AB_WARP_READER=${reader} AB_WARP_TEMPLATE=${app.profiles.warp}
    export AB_LAUNCHER_READER=${reader} AB_PRIVACY_TEMPLATE="$PWD/profile"
    export AB_MAIN=${app.main} AB_LOG="$PWD/log" AB_PROVIDER=provider
    export SYNC_NAME=nix-apple-business
    bash ${./sync-test.sh} ${../mdm/sync-gate.sh} ${sync} || { cat log; exit 1; }
    touch "$out"
  ''
