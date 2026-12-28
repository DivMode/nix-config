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
    ];
  blueprint =
    id: name:
    builtins.toJSON {
      inherit id name;
      type = "blueprints";
      status = "";
      description = "";
      app_license_deficient = false;
      created_date_time = "";
      updated_date_time = "";
    };
  plans = pkgs.replaceVars ./guard.tftest.hcl {
    studio = blueprint "studio" "nix-config mac-studio";
    travel = blueprint "travel" "nix-config travel-mac";
    duplicate = blueprint "duplicate" "nix-config travel-mac";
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
  studioPrivacy = import ../mdm/privacy.nix {
    inherit lib pkgs;
    inherit (app.agentPrivacy) identifier;
    local = example;
    launcher = "/fixture/launcher";
    travel = false;
  };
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
      StudioTokenIds) printf '%s\n' 'stored copy: jti=studio issued=?' 'in use:      jti=studio issued=?' 'stored copy matches the token in use' ;;
      certificate) cat certificate.pem ;;
      op://00000000000000000000000001/00000000000000000000000001/access-token) printf %s "$(<token)" ;;
      auth_client_secret) printf %s "$(<warp-token)" ;;
      *) printf 'fixture-%s' "$1" ;;
    esac
  '';
  # Exercise the packaged bootstrap with the same Bash as its LaunchDaemon.
  tofu = pkgs.writeScript "tofu" ''
    #!/bin/bash
    set -eu
    if { /usr/bin/env; printf '%s\n' "$@"; } | /usr/bin/grep -Eq 'fixture[.]|fixture-(network|ConnectFallback|auth_client)'; then
      echo "Enrollment credentials escaped the profile" >&2
      exit 1
    fi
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
    if [[ $1 == plan ]]; then
      [[ $(<backend) == "-backend-config=path=$TMPDIR/status.tfstate" && -z ''${TF_VAR_profile+x} ]]
      cmp main.tf.json "$(<../status-config)"
      [[ -e ../no-records ]] || printf 'private record\nChanges to Outputs:\n'
      echo 'public record'
      exit
    fi
    [[ $(<backend) == "-backend-config=path=''${PWD%/*}/terraform.tfstate" ]]
    [[ $1 == apply ]]
    [[ $(<"$TF_VAR_profile") == *'certificate leaf = H"'* && $(<"$TF_VAR_profile") != *@REQUIREMENT@* ]]
    [[ -z ''${TF_VAR_warp+x} && -z ''${TF_VAR_bootstrap+x} ]]
    if [[ -e ../privacy.mobileconfig ]]; then
      cmp "$TF_VAR_profile" ../privacy.mobileconfig
      echo '{}' > ../terraform.tfstate
      exit
    fi
    [[ $(/usr/bin/stat -f %Lp "$TMPDIR") == 700 && $(/usr/bin/stat -f %Lp "$TF_VAR_profile") == 600 ]]
    profiles=("$TMPDIR"/*.mobileconfig)
    [[ ''${#profiles[@]} == 1 && ''${profiles[0]} == "$TF_VAR_profile" ]]
    cp "$TF_VAR_profile" ../rendered.mobileconfig
    /usr/bin/plutil -convert json -o ../travel.json "$TF_VAR_profile"
    ${lib.getExe pkgs.jq} -e '
      [.PayloadContent[] | select(.PayloadType == "com.apple.ManagedClient.preferences")] |
      select(length == 5 and all(.[]; (.PayloadContent | length) == 1)
        and (map(.PayloadIdentifier) | unique | length) == 5
        and (map(.PayloadUUID) | unique | length) == 5) |
      map(.PayloadContent) | add | map_values(.Forced[0].mcx_preference_settings)' ../travel.json > domains
    ${lib.getExe pkgs.jq} -e --rawfile secret ../warp-token '
      .["com.cloudflare.warp"] == {
        organization: "fixture-organization", auth_client_id: "fixture-auth_client_id",
        auth_client_secret: ($secret | rtrimstr("\n")), service_mode: "warp",
        auto_connect: 0, switch_locked: true, onboarding: false
      }' domains >/dev/null
    # Chrome asks before it turns on an extension that its policy doesn't install.
    ${lib.getExe pkgs.jq} -e '.["com.google.Chrome"].ExtensionSettings | length > 0 and
      all(.[]; (.installation_mode | IN("force_installed", "normal_installed")) and (.update_url | startswith("https://")))' \
      domains >/dev/null
    echo "diagnostic $(<../warp-token)" >&2
    # Feed the actual rendered preferences to the packaged Mac's preflight.
    # No network, launchd or system preference writes.
    ${lib.getExe pkgs.jq} -e '.["${metadata.identifier}"]' domains > prefs
    ${lib.getExe pkgs.jq} -e --arg login '${example.user}' --slurpfile profile ../travel.json '
      .["${app.agentPrivacy.identifier}.privacy"] |
      select(.LauncherRequirement == $profile[0].PayloadContent[1].Services.SystemPolicyAllFiles[0].CodeRequirement
        and .ExpectedLogin == $login)' domains > privacy
    (
      source ${../../../scripts/bootstrap.sh}
      work=$PWD
      if ${launcher}/bin/install-agent check-delivery ../certificate.pem ${app.agentPrivacy.identifier} absent; then exit 1; fi
      ${launcher}/bin/install-agent check-delivery ../certificate.pem ${app.agentPrivacy.identifier} privacy
      if ${launcher}/bin/install-agent check-delivery ../issued.pem ${app.agentPrivacy.identifier} privacy; then exit 1; fi
      prepare_enrollment prefs
      [[ $(managed_repository prefs) == '${repository}' ]]
      [[ $(managed_host prefs) == travel-mac && $(managed_data_volume prefs) == internal ]]
      [[ $(/usr/bin/stat -f %Lp header) == 600 ]]
      printf '%s\n' "Authorization: Bearer $(<../token)" \
        'CF-Access-Client-Id: fixture-ConnectFallbackClientId' \
        'CF-Access-Client-Secret: fixture-ConnectFallbackClientSecret' | cmp - header
      cat header >&2
      # The same item can be edited after Apple received the settings.
      printf '{"vault":{"id":"%s"},"id":"%s","fields":[{"label":"access-token","value":"fixture-StudioToken"}]}' \
        "$vault" "$item" > item
      if (finish_enrollment); then
        echo "Accepted a replacement credential during enrollment" >&2
        exit 1
      fi
      [[ ! -e connect ]]
      printf '{"vault":{"id":"%s"},"id":"%s","fields":[{"label":"access-token","value":"%s"}]}' \
        "$vault" "$item" "$(<../token)" > item
      finish_enrollment
      [[ $(/usr/bin/stat -f %Lp connect) == 600 ]]
      printf '%s\n' 'OP_CONNECT_HOST=${primary}' "OP_CONNECT_TOKEN=$(<../token)" \
        'OP_CONNECT_PRIMARY_TUNNEL_ONLY=1' 'OP_CONNECT_FALLBACK_HOST=${fallback}' \
        'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_ID=fixture-ConnectFallbackClientId' \
        'OP_CONNECT_FALLBACK_CF_ACCESS_CLIENT_SECRET=fixture-ConnectFallbackClientSecret' \
        | sort | cmp - <(sort connect)
    )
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
      cat "$1" > "$work/main.tf.json"
      cp "$2" "$work/guard.tftest.hcl"
      ${lib.getExe app.tofu} -chdir="$work" init -input=false -no-color
      ${lib.getExe app.tofu} -chdir="$work" validate -no-color
      if [[ $1 == ${app.main} ]]; then
        cp rendered.mobileconfig "$work/travel.mobileconfig"
        jq '.PayloadContent += [.PayloadContent[] | select(.PayloadType == "com.apple.notificationsettings")]' \
          travel.json > "$work/duplicate.json"
        /usr/bin/plutil -convert xml1 -o "$work/duplicate.mobileconfig" "$work/duplicate.json"
        # OpenTofu 1.11's mock provider cannot import or change prior state on
        # refresh. Seed both devices and all three former package assignments.
        # Later plans use the real relationships and production lifecycle.
        jq '.variable.seed_members.default = .resource.axm_blueprint.mac.device_ids |
          .locals.list_count = .resource.axm_blueprint.mac.count |
          .locals.list_packages = .resource.axm_blueprint.mac.package_ids |
          .resource.axm_blueprint.mac.package_ids = "''${length(var.seed_members) > 0 ? data.axm_packages.all.packages[*].id : local.list_packages}" |
          .resource.axm_blueprint.mac.count = "''${length(var.seed_members) > 0 ? 1 : local.list_count}" |
          .resource.axm_blueprint.mac.device_ids = "''${var.seed_members}"' "$1" > "$work/main.tf.json"
      fi
      ${lib.getExe app.tofu} -chdir="$work" test -no-color
    }
    plans ${studioApp.main} ${./studio.tftest.hcl}
    plans ${app.status} ${./status.tftest.hcl}
    jq -e 'has("resource") or has("import") or has("removed") | not' ${app.status}
    jq -e '.resource | (keys == ["axm_blueprint","axm_configuration"]) and
      (.axm_configuration | keys == ["privacy"]) and
      .axm_blueprint.mac.configuration_ids == ["''${axm_configuration.privacy.id}"] and
      .axm_blueprint.mac.lifecycle.prevent_destroy == true' ${studioApp.main}
    jq -e '.resource.axm_blueprint.mac.lifecycle.prevent_destroy == true and
      any(.import[]; .to == "axm_blueprint.mac[0]") and
      all(.data | keys[]; startswith("axm_organization_device") | not)' ${app.main}
    jq -e '.provider.axm == {"scope":"business.api"}' ${app.main}
    # The mock provider invents empty sets for omitted computed attributes.
    jq -e '(.resource | keys == ["axm_blueprint","axm_configuration"]) and
      (.resource.axm_configuration | keys == ["privacy"]) and
      .resource.axm_configuration.privacy.lifecycle.prevent_destroy == true and
      .resource.axm_configuration.privacy.configuration_profile == "''${sensitive(file(var.profile))}" and
      (.import | map(.to) | sort) == ["axm_blueprint.mac[0]", "axm_configuration.privacy"] and
      (.removed | map(.from) | sort) == ["axm_configuration.travel", "axm_default_device_assignment.org"] and
      all(.removed[]; .lifecycle.destroy == false) and
      (.resource.axm_blueprint.mac | .device_ids == [] and .user_ids == [] and .user_group_ids == [])' ${app.main}
    if grep -qE 'FixtureItem|AXM_(CLIENT_ID|KEY_ID|PRIVATE_KEY)|BEGIN PRIVATE KEY' \
        ${script} ${lib.getExe app} ${app.main} ${app.agentPrivacy.profile} ${lib.getExe studioApp} ${studioApp.main}; then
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
    export AB_STUDIO_TOKEN_ITEM=bbbbbbbbbbbbbbbbbbbbbbbbbb
    export AB_BOOTSTRAP_READER=${reader}
    export AB_CONNECT_HOST='${primary}' AB_FALLBACK_HOST='${fallback}'
    export AB_REPOSITORY='${repository}'
    export AB_WARP_READER=${reader}
    export AB_LAUNCHER_READER=${reader} AB_PRIVACY_TEMPLATE=${app.agentPrivacy.profile}
    export AB_MAIN=${app.main} AB_STATUS=${app.status} AB_LOG="$PWD/log"
    echo "$AB_STATUS" > status-config
    bash ${./sync-test.sh} ${sync app} || { cat log; exit 1; }
    /usr/bin/plutil -lint rendered.mobileconfig
    grep -q 'nix-agent-launcher' rendered.mobileconfig
    plans ${app.main} ${plans}
    /usr/bin/plutil -convert json -o studio.json ${studioPrivacy}
    jq -es --arg team '${metadata.warp.teamIdentifier}' '
      def types: [.PayloadContent[].PayloadType] | sort;
      def restrictions: [.PayloadContent[] | select(.PayloadType == "com.apple.applicationaccess" or
        .PayloadType == "com.apple.system-extension-policy")];
      def rules: [.PayloadContent[] | select(.PayloadType == "com.apple.servicemanagement") |
        .Rules[] | del(.Comment)] | sort;
      (.[0] | types) as $studio | (.[1] | types) as $travel |
      "com.apple.SetupAssistant.managed" as $setup |
      {
        allowAssistant: false, allowAppleIntelligenceReport: false, allowDiagnosticSubmission: false,
        allowExternalIntelligenceIntegrations: false, allowGenmoji: false,
        allowImagePlayground: false, allowMailSmartReplies: false, allowMailSummary: false,
        allowNotesTranscription: false, allowNotesTranscriptionSummary: false, allowSafariSummary: false,
        allowWritingTools: false
      } as $travelOnly |
      $studio == ["com.apple.TCC.configuration-profile-policy", "com.apple.applicationaccess",
        "com.apple.notificationsettings", "com.apple.servicemanagement", "com.apple.system-extension-policy"] and
      $travel == ($studio + [range(5) | "com.apple.ManagedClient.preferences"] + ["com.apple.MCX", $setup] | sort) and
      (.[1].PayloadContent[] | select(.PayloadType == "com.apple.MCX")
        | ."com.apple.EnergySaver.desktop.ACPower"."System Sleep Timer") == 0 and
      (.[1].PayloadContent[] | select(.PayloadType == $setup) | .SkipSetupItems | sort) == [
        "Accessibility", "AppStore", "Appearance", "AppleID", "Biometric", "Diagnostics", "EnableLockdownMode",
        "FileVault", "Intelligence", "Keyboard", "LiquidGlass", "OSShowcase", "Payment", "Privacy", "Restore", "ScreenTime", "Siri", "SoftwareUpdate", "TOS",
        "TapToSetup", "TermsOfAddress", "UpdateCompleted", "Wallpaper", "Welcome", "iCloudDiagnostics", "iCloudStorage"
      ] and
      (.[0] | restrictions | map(if .PayloadType == "com.apple.applicationaccess"
        then . + $travelOnly else . end)) == (.[1] | restrictions) and
      all(.[0] | restrictions[]; (keys - ($travelOnly | keys)) == keys) and
      all(.[0] | rules[]; .RuleValue != $team and .RuleValue != "com.displaylink.") and
      (.[1] | rules) == ((.[0] | rules) + [
        {RuleType: "TeamIdentifier", RuleValue: $team},
        {RuleType: "BundleIdentifierPrefix", RuleValue: "com.displaylink.", TeamIdentifier: "73YQY62QM3"}
      ] | sort)
    ' studio.json travel.json
    echo 'PASS: separate travel preferences, setup skips, no sleep and travel-only WARP and DisplayLink background rules'
    jq -es --arg bundle '${metadata.warp.identifier}' '
      def alerts: [.PayloadContent[] | select(.PayloadType == "com.apple.notificationsettings") | .NotificationSettings[]];
      (.[0] | alerts) as $studio | (.[1] | alerts) as $travel |
      "com.displaylink.DisplayLinkUserAgent" as $displaylink |
      all($studio[]; .BundleIdentifier != $bundle and .BundleIdentifier != $displaylink) and
      ($travel | sort) == ($studio + [
        {BundleIdentifier: $bundle, NotificationsEnabled: true, AlertType: 2},
        {BundleIdentifier: $displaylink, NotificationsEnabled: true}
      ] | sort)
    ' studio.json travel.json
    echo 'PASS: only travel permissions add Cloudflare One and DisplayLink alerts'
    jq -es --arg setup '${metadata.launcher}' '
      map(.PayloadContent[1].Services | del(.AppleEvents)) as [$plain, $granted] |
      ([$plain, $granted] | map(map_values(sort))) as [$studio, $travel] |
      "com.displaylink.DisplayLinkUserAgent" as $displaylink |
      ($travel.ScreenCapture | map(select(.Identifier == $displaylink))) as $display |
      all($studio[][]; .Identifier != $displaylink) and
      all($travel | del(.ScreenCapture)[][]; .Identifier != $displaylink) and
      ($display | length) == 1 and $display[0].IdentifierType == "bundleID" and
      $display[0].Authorization == "AllowStandardUserToSetSystemService" and
      ($display[0].CodeRequirement | contains("73YQY62QM3") and contains($displaylink)) and
      $studio.ScreenCapture == $studio.ListenEvent and
      $travel.ScreenCapture == ($travel.ListenEvent + $display | sort) and
      all($studio, $travel; .ListenEvent == (.Accessibility | map(.Authorization = "AllowStandardUserToSetSystemService"))) and
      ($studio | keys) == ($travel | keys) and
      ([$travel.Camera, $travel.Microphone] | all(. == null)) and
      # The launcher comes first, under another path and requirement here.
      ($plain.Accessibility[1:] - $granted.Accessibility[1:]) == [] and
      ($granted.Accessibility[1:] - $plain.Accessibility[1:] | map(.Identifier) | sort) ==
        [$setup, "com.adobe.Acrobat.Pro", "com.adobe.distiller"] and
      all($travel.Accessibility[]; .Authorization == "Allow") and
      all($studio, $travel; .Accessibility as $every | del(.ScreenCapture, .ListenEvent) | all(.[]; . == $every)) and
      all($studio[][]; .Identifier != $setup) and
      ($travel.SystemPolicyAllFiles | map(select(.Identifier == $setup) | [.IdentifierType, .CodeRequirement])) ==
        [["path", $granted.SystemPolicyAllFiles[0].CodeRequirement]]
    ' studio.json travel.json
    echo 'PASS: only travel adds the setup launcher, Acrobat and a screen recording switch for DisplayLink'
    echo 'PASS: screen recording and input monitoring are left to a person, without a password'
    jq -es --arg home '${example.homeDirectory}' '
      all(.[]; .PayloadContent[1].Services.AppleEvents == [{
        Identifier: ($home + "/.t3/runtime/launcher/t3"),
        IdentifierType: "path",
        CodeRequirement: "identifier t3 and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = ARK85ZXQ4Z",
        AEReceiverIdentifier: "com.openai.sky.CUAService",
        AEReceiverIdentifierType: "bundleID",
        AEReceiverCodeRequirement: "identifier \"com.openai.sky.CUAService\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = \"2DC432GLL2\"",
        Authorization: "Allow"
      }])' studio.json travel.json
    echo 'PASS: rendered PPPC grants Apple Events to exactly the signed T3 sender and Computer Use receiver'

    # The Studio needs only its own locally rendered profile and the API reader.
    mkdir studio
    requirement=$(jq -r '.PayloadContent[1].Services.SystemPolicyAllFiles[0].CodeRequirement' travel.json)
    sed "s/@REQUIREMENT@/$requirement/g" ${studioPrivacy} > studio/privacy.mobileconfig
    cd studio
    unset AB_LAUNCHER_READER AB_BOOTSTRAP_READER AB_WARP_READER
    export AB_MAIN=${studioApp.main} AB_LOG="$PWD/log" AB_PROFILE="$PWD/privacy.mobileconfig"
    export AB_BLUEPRINT=Studio
    bash ${sync studioApp} apply
    [[ $(<calls) == $'init\napply' ]]
    touch "$out"
  ''
