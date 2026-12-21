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
  assetUrl = "https://example.invalid/nix-config-bootstrap.pkg";
  repository = "https://example.invalid/fixture.git";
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
      (registered "id-installer" (
        metadata
        // {
          inherit hash;
          url = assetUrl;
        }
      ))
      (registered "id-warp" metadata.warp)
      (registered "id-dialog" metadata.dialog)
    ];
  device =
    overrides:
    builtins.toJSON (
      {
        id = "FIXTURE";
        type = "orgDevices";
        serial_number = "FIXTURE";
        status = "ASSIGNED";
        product_family = "MAC";
        device_model = "MacBook Pro";
        added_to_org_date_time = "RECENT";
        released_from_org_date_time = null;
        bluetooth_mac_address = "";
        color = "";
        device_capacity = "";
        eid = "";
        ethernet_mac_address = [ ];
        imei = [ ];
        is_mdm_migration_capable = false;
        mdm_migration_deadline_date_time = "";
        mdm_migration_status = "";
        meid = [ ];
        order_date_time = "";
        order_number = "";
        part_number = "";
        product_type = "";
        purchase_source_id = "";
        purchase_source_type = "";
        releaser_entity_type = "";
        releaser_id = "";
        updated_date_time = "";
        wifi_mac_address = "";
      }
      // overrides
    );
  plans = pkgs.replaceVars ./guard.tftest.hcl {
    mac = device { };
    second = device { id = "second"; };
    old = device { added_to_org_date_time = "2001-01-01T00:00:00Z"; };
    other = device { product_family = "IPAD"; };
    valid = packages signedHash;
    stale = packages (builtins.hashString "sha256" "stale");
  };
  example = import ../../../local.example.nix;
  item = "op://ExampleVault/FixtureItem";
  primary = "http://127.0.0.1:8091";
  fallback = "https://access.example.invalid";
  activation =
    host: reference: hash:
    let
      settings = if host == "travel-mac" then identity.forTravel example else example;
    in
    (mkDarwin host (
      settings
      // {
        system = pkgs.stdenv.hostPlatform.system;
        appleBusiness = {
          # Existing backups may contain obsolete selection keys.
          studioSerial = "old";
          travelSerial = "old";
          bootstrapSha256 = hash;
          bootstrapUrl = if hash == null then null else assetUrl;
          bootstrapRepository = if hash == null then null else repository;
        };
        onePassword =
          settings.onePassword
          // {
            connectHost = primary;
            connectFallbackHost = fallback;
            connectFallbackClientIdReference = "${item}/client-id";
            connectFallbackClientSecretReference = "${item}/client-secret";
            appleBusinessApiReference = reference;
          }
          // lib.optionalAttrs (hash != null) {
            travelBootstrapReference = item;
            travelWarpReference = item;
            travelLauncherReference = item;
          };
      }
    )).config;
  studio = activation "example-mac" item signedHash;
  beforeTravel = activation "example-mac" item null;
  post = config: config.system.activationScripts.postActivation.text;
  app = studio.system.build.apple-business;
  studioApp = beforeTravel.system.build.apple-business-studio;
  script = pkgs.writeText "studio-post-activation" (
    builtins.unsafeDiscardStringContext (post studio)
  );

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
  sync =
    command:
    shell.writeShellScript "sync" ''
      set -euo pipefail
      umask 077
      ${command.run}
    '';
  reader = shell.writeShellScript "read-field" ''
    case $1 in
      VaultID|ItemID) printf '%026d' 1 ;;
      ConnectHost) printf %s '${primary}' ;;
      certificate) cat certificate.pem ;;
      BootstrapToken) printf %s "$(<token)" ;;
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
    [[ $1 == apply ]]
    [[ $(<"$TF_VAR_profile") == *'certificate leaf = H"'* && $(<"$TF_VAR_profile") != *@REQUIREMENT@* ]]
    if [[ -z ''${TF_VAR_warp+x} ]]; then
      [[ -z ''${TF_VAR_bootstrap+x} && ! -e warp.mobileconfig && ! -e bootstrap.mobileconfig ]]
      cmp "$TF_VAR_profile" ../privacy.mobileconfig
      echo '{}' > ../terraform.tfstate
      exit
    fi
    cp "$TF_VAR_profile" ../rendered.mobileconfig
    if [[ -z $TF_VAR_warp ]]; then
      [[ -z $TF_VAR_bootstrap && ! -e warp.mobileconfig && ! -e bootstrap.mobileconfig ]]
      exit
    fi
    [[ $(<"$TF_VAR_warp") == *"$(<../warp-token)"* && $(<"$TF_VAR_warp") == *com.cloudflare.warp* ]]
    # Apple Business accepts only Apple payload types; WARP reads its domain.
    /usr/bin/plutil -convert json -o - "$TF_VAR_warp" |
      ${lib.getExe pkgs.jq} -e --arg secret "$(<../warp-token)" '.PayloadContent[0] | .PayloadType == "com.apple.ManagedClient.preferences" and
        (.PayloadContent["com.cloudflare.warp"].Forced[0].mcx_preference_settings | .auth_client_secret == $secret and .service_mode == "warp")' >/dev/null
    echo "diagnostic $(<../warp-token)" >&2
    if [[ -n $TF_VAR_bootstrap ]]; then
      [[ $(<"$TF_VAR_bootstrap") == *com.apple.ManagedClient.preferences* ]]
      # Feed the actual rendered preferences to the packaged Mac's preflight.
      # No network, launchd or system preference writes.
      /usr/bin/plutil -convert json -o - "$TF_VAR_bootstrap" |
        ${lib.getExe pkgs.jq} -e '.PayloadContent[0].PayloadContent["${metadata.identifier}"].Forced[0].mcx_preference_settings' > prefs
      /usr/bin/plutil -convert json -o - "$TF_VAR_profile" |
        ${lib.getExe pkgs.jq} -e '
          .PayloadContent[0].Services.SystemPolicyAllFiles[0].CodeRequirement as $grant |
          .PayloadContent[].PayloadContent["${app.agentPrivacy.identifier}.privacy"].Forced[0].mcx_preference_settings |
          select(.LauncherRequirement == $grant)' > privacy
      (
        source ${../../../scripts/bootstrap.sh}
        work=$PWD
        if (require_privacy prefs absent); then exit 1; fi
        require_privacy prefs privacy
        /usr/bin/plutil -replace LauncherRequirement -string stale privacy
        if (require_privacy prefs privacy); then exit 1; fi
        prepare_enrollment prefs
        [[ $(managed_repository prefs) == '${repository}' ]]
        [[ $(managed_host prefs) == travel-mac && $(managed_data_volume prefs) == internal ]]
        [[ $(/usr/bin/stat -f %Lp header) == 600 ]]
        printf '%s\n' "Authorization: Bearer $(<../token)" \
          'CF-Access-Client-Id: fixture-ConnectFallbackClientId' \
          'CF-Access-Client-Secret: fixture-ConnectFallbackClientSecret' | cmp - header
        cat header >&2
        printf '{"vault":{"id":"%s"},"id":"%s","fields":[{"label":"access-token","value":"fixture-travel"}]}' \
          "$vault" "$item" > item
        finish_enrollment
        [[ $(/usr/bin/stat -f %Lp connect) == 600 ]]
        printf '%s\n' 'OP_CONNECT_HOST=${primary}' 'OP_CONNECT_TOKEN=fixture-travel' \
          'OP_CONNECT_PRIMARY_TUNNEL_ONLY=1' 'OP_CONNECT_FALLBACK_HOST=${fallback}' \
          'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_ID=fixture-ConnectFallbackClientId' \
          'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_SECRET=fixture-ConnectFallbackClientSecret' \
          | sort | cmp - <(sort connect)
      )
    else
      [[ ! -e bootstrap.mobileconfig ]]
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
  studio.system.build ? apple-business
  && studio.system.build ? apple-business-studio
  && !(beforeTravel.system.build ? apple-business)
  && !(lib.hasInfix "nix-config-apple-business" (post studio))
  &&
    lib.all
      (config: !(config.system.build ? apple-business || config.system.build ? apple-business-studio))
      [
        (activation "travel-mac" item signedHash)
        (activation "example-mac" null signedHash)
      ]
) "Only the configured Studio may offer manual Apple Business commands";
pkgs.runCommand "apple-business-check"
  {
    nativeBuildInputs = [
      pkgs.jq
      pkgs.coreutils
      pkgs.openssl
    ];
  }
  ''
    export HOME="$PWD" HTTP_PROXY=http://127.0.0.1:0 HTTPS_PROXY=http://127.0.0.1:0
    plans() {
      local work
      work=$(mktemp -d)
      cp "$1" "$work/main.tf.json"
      sed "s/RECENT/$(date -u '+%Y-%m-%dT%H:%M:%SZ')/g" "$2" > "$work/guard.tftest.hcl"
      ${lib.getExe app.tofu} -chdir="$work" init -input=false -no-color
      ${lib.getExe app.tofu} -chdir="$work" validate -no-color
      ${lib.getExe app.tofu} -chdir="$work" test -no-color
    }
    plans ${app.main} ${plans}
    plans ${studioApp.main} ${./studio.tftest.hcl}
    jq -e '.resource | (keys == ["axm_blueprint","axm_configuration"]) and
      (.axm_configuration | keys == ["privacy"]) and
      .axm_blueprint.mac.configuration_ids == ["''${axm_configuration.privacy.id}"] and
      .axm_blueprint.mac.lifecycle.prevent_destroy == true' ${studioApp.main}
    jq -e '.resource.axm_blueprint.mac.lifecycle.prevent_destroy == true' ${app.main}
    jq -e '.provider.axm == {"scope":"business.api"}' ${app.main}
    # The mock provider invents empty sets for omitted computed attributes.
    # Only explicit empty sets clear recipients on import.
    jq -e '(.resource | has("axm_default_device_assignment") | not) and
      .removed == [{"from":"axm_default_device_assignment.org","lifecycle":{"destroy":false}}] and
      (.resource.axm_blueprint.mac | .user_ids == [] and .user_group_ids == [])' ${app.main}
    if grep -qE 'FixtureItem|AXM_(CLIENT_ID|KEY_ID|PRIVATE_KEY)|BEGIN PRIVATE KEY' \
        ${script} ${lib.getExe app} ${app.main} ${lib.getExe studioApp} ${studioApp.main}; then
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
    export AB_BLUEPRINT=travel
    export AB_BOOTSTRAP_READER=${reader} AB_BOOTSTRAP_TEMPLATE=${app.profiles.bootstrap}
    export AB_CONNECT_HOST='${primary}' AB_FALLBACK_HOST='${fallback}'
    export AB_REPOSITORY='${repository}'
    export AB_WARP_READER=${reader} AB_WARP_TEMPLATE=${app.profiles.warp}
    export AB_LAUNCHER_READER=${reader} AB_PRIVACY_TEMPLATE="$PWD/profile"
    export AB_MAIN=${app.main} AB_LOG="$PWD/log"
    cp ${app.agentPrivacy.profile} profile
    chmod u+w profile
    bash ${./sync-test.sh} ${sync app} || { cat log; exit 1; }
    /usr/bin/plutil -lint rendered.mobileconfig
    grep -q 'nix-agent-launcher' rendered.mobileconfig
    /usr/bin/plutil -convert json -o - rendered.mobileconfig | jq -e --arg home '${example.homeDirectory}' '
      .PayloadContent[0].Services.AppleEvents == [{
        Identifier: ($home + "/.t3/runtime/launcher/t3"),
        IdentifierType: "path",
        CodeRequirement: "identifier t3 and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = ARK85ZXQ4Z",
        AEReceiverIdentifier: "com.openai.sky.CUAService",
        AEReceiverIdentifierType: "bundleID",
        AEReceiverCodeRequirement: "identifier \"com.openai.sky.CUAService\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = \"2DC432GLL2\"",
        Authorization: "Allow"
      }]'
    echo 'PASS: rendered PPPC grants Apple Events to exactly the signed T3 sender and Computer Use receiver'

    # The Studio needs only its own locally rendered profile and the API reader.
    mkdir studio
    cp rendered.mobileconfig studio/privacy.mobileconfig
    cd studio
    unset AB_LAUNCHER_READER AB_BOOTSTRAP_READER AB_WARP_READER
    export AB_MAIN=${studioApp.main} AB_LOG="$PWD/log" AB_PROFILE="$PWD/privacy.mobileconfig"
    export AB_BLUEPRINT=Studio
    bash ${sync studioApp} apply
    [[ $(<calls) == $'init\napply' ]]
    touch "$out"
  ''
