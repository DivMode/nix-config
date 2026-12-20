{
  pkgs,
  mkDarwin,
  identity,
}:
let
  inherit (pkgs) lib;
  shell = import ../../../lib/shell.nix { inherit pkgs; };
  metadata = import ../../../bootstrap/metadata.nix;
  signedHash = builtins.hashString "sha256" "fixture";
  registered = id: package: {
    inherit id;
    inherit (package) name url hash;
    bundle_ids = [ package.identifier ];
    type = "packages";
    description = "";
    version = "";
    created_date_time = "";
    updated_date_time = "";
  };
  packages =
    hash:
    builtins.toJSON [
      (registered "id-installer" (metadata // { inherit hash; }))
      (registered "id-warp" metadata.warp)
    ];
  plans = pkgs.replaceVars ./guard.tftest.hcl {
    valid = packages signedHash;
    stale = packages (builtins.hashString "sha256" "stale");
  };
  example = import ../../../local.example.nix;
  item = "op://ExampleVault/FixtureItem";
  primary = "http://127.0.0.1:8091";
  fallback = "https://access.example.invalid";
  activation =
    host: reference:
    let
      settings = if host == "travel-mac" then identity.forTravel example else example;
    in
    (mkDarwin host (
      settings
      // {
        system = pkgs.stdenv.hostPlatform.system;
        appleBusiness.bootstrapSha256 = signedHash;
        onePassword = settings.onePassword // {
          connectHost = primary;
          connectFallbackHost = fallback;
          connectFallbackClientIdReference = "${item}/client-id";
          connectFallbackClientSecretReference = "${item}/client-secret";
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
  launcher = pkgs.callPackage ../agent-launcher/package.nix { };
  itemWriter = shell.writeShellScriptBin "nix-config-connect-item" ''
    set -eu
    if [[ $1 == find ]]; then exit 0; fi
    [[ $1 == put && $2 == fixture && $3 == travel && $(stat -c %a "$4") == 600 ]]
    pwd > "$HOME/issue-dir"
    jq -er '.fields[] | select(.label == "certificate") | .value' "$4" > "$HOME/issued.pem"
    jq -er '.fields[] | select(.label == "private_key") | .value' "$4" > "$HOME/identity.pem"
    cat "$HOME/issued.pem" >> "$HOME/identity.pem"
  '';
  sync = shell.writeShellScript "sync" ''
    set -euo pipefail
    umask 077
    ${app.run}
  '';
  reader = shell.writeShellScript "read-field" ''
    case $1 in
      VaultID|ItemID) printf '%026d' 1 ;;
      ConnectHost) printf %s '${primary}' ;;
      BootstrapToken) printf %s "$(<token)" ;;
      certificate) cat certificate.pem ;;
      auth_client_secret) printf %s "$(<warp-token)" ;;
      *) printf 'fixture-%s' "$1" ;;
    esac
  '';
  # Exercise the packaged bootstrap with the same Bash as its LaunchDaemon.
  tofu = pkgs.writeScript "tofu" ''
    #!/bin/bash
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
      [[ $(<"$TF_VAR_bootstrap") == *com.apple.ManagedClient.preferences* ]]
      # Feed the actual rendered preferences to the packaged mini's preflight.
      # No network, launchd or system preference writes.
      /usr/bin/plutil -convert json -o - "$TF_VAR_bootstrap" |
        ${lib.getExe pkgs.jq} -e '.PayloadContent[0].PayloadContent["${metadata.identifier}"].Forced[0].mcx_preference_settings' > prefs
      (
        source ${../../../scripts/bootstrap.sh}
        work=$PWD
        prepare_enrollment prefs
        [[ $(/usr/bin/stat -f %Lp header) == 600 ]]
        printf '%s\n' "Authorization: Bearer $(<../token)" \
          'CF-Access-Client-Id: fixture-ConnectFallbackClientId' \
          'CF-Access-Client-Secret: fixture-ConnectFallbackClientSecret' | cmp - header
        cat header >&2
        printf '{"vault":{"id":"%s"},"id":"%s","fields":[{"label":"access-token","value":"fixture-mini"}]}' \
          "$vault" "$item" > item
        finish_enrollment
        [[ $(/usr/bin/stat -f %Lp connect) == 600 ]]
        printf '%s\n' 'OP_CONNECT_HOST=${primary}' 'OP_CONNECT_TOKEN=fixture-mini' \
          'OP_CONNECT_PRIMARY_TUNNEL_ONLY=1' 'OP_CONNECT_FALLBACK_HOST=${fallback}' \
          'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_ID=fixture-ConnectFallbackClientId' \
          'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_SECRET=fixture-ConnectFallbackClientSecret' \
          | sort | cmp - <(sort connect)
      )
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
      printf '{\n  "version":4,"serial":7,\n  "resources":[{"profile":"%s"}]\n}\n' "$(<../warp-token)" >&2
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
    cp ${plans} "$work/guard.tftest.hcl"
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
    (
      umask 077
      export PATH=${itemWriter}/bin:$PATH
      ${launcher}/bin/install-agent issue fixture travel
      [[ ! -e $(<issue-dir) ]]
      openssl x509 -in issued.pem -pubkey -noout > cert.pub
      openssl pkey -in identity.pem -passin pass: -pubout > key.pub
      cmp cert.pub key.pub
      ${launcher}/bin/install-agent check-certificate issued.pem
      if ${launcher}/bin/install-agent check-certificate certificate.pem; then exit 1; fi
      echo "PASS: private launcher issuance, cleanup and mismatched certificate rejection"
    )
    export AB_BOOTSTRAP_READER=${reader} AB_BOOTSTRAP_TEMPLATE=${app.profiles.bootstrap} AB_SERIAL=FIXTURE
    export AB_CONNECT_HOST='${primary}' AB_FALLBACK_HOST='${fallback}'
    export AB_WARP_READER=${reader} AB_WARP_TEMPLATE=${app.profiles.warp}
    export AB_LAUNCHER_READER=${reader} AB_PRIVACY_TEMPLATE="$PWD/profile"
    export AB_MAIN=${app.main} AB_LOG="$PWD/log" AB_PROVIDER=provider
    export SYNC_NAME=nix-apple-business
    bash ${./sync-test.sh} ${../mdm/sync-gate.sh} ${sync} || { cat log; exit 1; }
    touch "$out"
  ''
