{
  config,
  isStudio,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  inherit (lib)
    concatStringsSep
    escapeShellArg
    getExe
    hasInfix
    hasPrefix
    mapAttrsToList
    mkEnableOption
    mkIf
    mkMerge
    mkOption
    types
    ;

  cfg = config.nixConfig.secrets.onePassword;

  referenceIsSafe =
    reference:
    builtins.match "op://[^/]+/[^/]+/[^/?]+" reference != null
    && !(hasInfix "\n" reference)
    && !(hasInfix "\r" reference);

  setupBootstrap = cfg.setupBootstrap;
  travel = (local.host or "example-mac") == "travel-mac";
  fallbackHost = local.onePassword.connectFallbackHost or null;
  fallbackClientId = local.onePassword.connectFallbackClientIdReference or null;
  fallbackClientSecret = local.onePassword.connectFallbackClientSecretReference or null;
  fallbackConfigured =
    fallbackHost != null || fallbackClientId != null || fallbackClientSecret != null;
  connectEnvCommand = "${pkgs.python3}/bin/python3 ${../../scripts}/onepassword-connect-env.py";

  # Every 1Password read on this Mac goes through the self-hosted Connect
  # server, and nothing falls back to anything else (owner ruling, restated
  # 2026-10-07: "Everything should be using connect. Nothing should be using
  # my desktop one password app."). The `op` CLI runtime launcher, the
  # desktop application's SSH agent and the service account (its cached
  # token, `op read` bootstrap and SDK write command) were removed on
  # 2026-10-07; all three had been switched off since the move to Connect.

  # Keep the 1Password copy of the token current, so a new Mac is set up
  # with the token this one uses: `nix-config-connect-store-token ids`
  # shows token IDs (never tokens), `... store` writes it and reads back.
  connectStoreToken = shell.writeShellApplication {
    name = "nix-config-connect-store-token";
    text = ''
      exec ${pkgs.python3}/bin/python3 ${../../scripts}/connect-store-token.py \
        ${escapeShellArg cfg.connect.envPath} ${escapeShellArg local.onePassword.connectReference} "$@"
    '';
  };

  # Replace the Connect token: `nix-config-connect-set-token TOKEN_FILE`.
  # A Connect token's vaults are fixed when it is issued (`op connect
  # token create --vault ...`), so granting a vault means issuing a new
  # token, and the setup wizard keeps any token that still works. Same
  # steps as the wizard's: write a 0600 candidate beside the env file,
  # publish it only after Connect accepts it. The host is local.nix's
  # connectHost; the token is read from a file, never an argument, so it
  # appears in no process list.
  connectSetToken = shell.writeShellApplication {
    name = "nix-config-connect-set-token";
    text = ''
      exec ${connectEnvCommand} ${escapeShellArg cfg.connect.envPath} replace-token \
        ${lib.optionalString travel "--tunnel-only"} \
        ${escapeShellArg local.onePassword.connectHost} "''${1:?usage: nix-config-connect-set-token TOKEN_FILE}"
    '';
  };

  # Replace the Connect token, optionally granting more vaults, in one step:
  # `nix-config-connect-rotate [--add-vault VAULT]... [--dry-run]`. See
  # scripts/connect-rotate.py; it never deletes the previous token.
  connectRotate = shell.writeShellApplication {
    name = "nix-config-connect-rotate";
    # Rotation reissues with bare vault IDs, which inherit the server's
    # permissions; the travel host's token is scoped per vault on the Studio
    # (`nix-config-op-owner connect token create`), so never rotate it here.
    text =
      if isStudio then
        ''
          exec ${pkgs.python3}/bin/python3 ${../../scripts}/connect-rotate.py \
            ${escapeShellArg cfg.connect.envPath} ${escapeShellArg local.onePassword.connectHost} \
            ${escapeShellArg (local.onePassword.connectServer or "")} \
            ${getExe connectSetToken} ${getExe connectStoreToken} "$@"
        ''
      else
        ''
          echo "nix-config-connect-rotate runs only on the Studio. Issue this host's token there with nix-config-op-owner connect token create." >&2
          exit 1
        '';
  };

  # AWS reads credentials by EXECUTING this and parsing its stdout
  # (`credential_process`). Nothing is cached to disk: the keys stay in
  # 1Password and are fetched per invocation through Connect
  # (scripts/aws-credential-connect.py). If Connect cannot answer, the aws call
  # fails loudly.
  awsCredentialProcess = shell.writeShellApplication {
    name = "aws-credential-connect";
    text = ''
      exec ${pkgs.python3}/bin/python3 ${../../scripts}/aws-credential-connect.py \
        ${escapeShellArg cfg.connect.envPath} "$@"
    '';
  };

  awsConfigText = concatStringsSep "\n" (
    mapAttrsToList (profileName: profile: ''
      [profile ${profileName}]
      region = ${profile.region}
      credential_process = ${getExe awsCredentialProcess} ${escapeShellArg profile.vault} ${escapeShellArg profile.item}
    '') local.onePassword.awsProfiles
  );
in
{
  options.nixConfig.secrets.onePassword = {
    setupBootstrap = mkOption {
      type = types.bool;
      readOnly = true;
      internal = true;
      default = builtins.getEnv "NIX_CONFIG_SETUP_BOOTSTRAP" == "1";
      description = "Whether this evaluation is the explicit install-only bootstrap generation.";
    };

    connect = {
      enable = mkEnableOption ''
        the cached 1Password Connect environment file every 1Password reader
        on this Mac uses.

        Deliberately NOT exported to shells: the env FILE is the interface,
        and each consumer reads it at its own invocation seam (the git signer
        and transport, the AWS credential process, the network-share mount,
        the local.nix backup, and the work monorepo's deploy seams)
      '';

      envPath = mkOption {
        type = types.str;
        default = "${config.xdg.configHome}/op/connect.env";
        description = ''
          Absolute path to the 0600 env file holding the primary endpoint,
          its Connect token, and optional fallback settings.
        '';
      };
    };

    aws.enable = mkEnableOption ''
      AWS profiles whose credentials are fetched from 1Password on demand
      through `credential_process`.

      No access key is ever written to disk: `~/.aws/config` names the profiles
      and points at a generated helper, and the helper resolves the keys per
      invocation. There is no `~/.aws/credentials` to leak or to go stale
    '';
  };

  config = mkMerge [
    {
      assertions = [
        {
          assertion = !cfg.connect.enable || referenceIsSafe local.onePassword.connectReference;
          message = "local.onePassword.connectReference must be a single-line op://vault/item/field URI. Use the item ID: the Connect credentials item is titled with parentheses.";
        }
        {
          assertion = !cfg.connect.enable || hasPrefix "http" local.onePassword.connectHost;
          message = "local.onePassword.connectHost must be the Connect server URL. It is machine-invariant: the work monorepo's sst.config.ts pins the same value and a per-machine divergence replaces every onepassword.Item.";
        }
        {
          assertion =
            !cfg.connect.enable
            || !fallbackConfigured
            || (
              builtins.isString fallbackHost
              && builtins.match "^https://[^/?#@[:space:]]+/?$" fallbackHost != null
              && builtins.isString fallbackClientId
              && referenceIsSafe fallbackClientId
              && builtins.isString fallbackClientSecret
              && referenceIsSafe fallbackClientSecret
            );
          message = "Set local.onePassword.connectFallbackHost to an HTTPS origin and set both connectFallbackClientIdReference and connectFallbackClientSecretReference to op://vault/item/field URIs, or omit all three.";
        }
      ];
    }

    (mkIf cfg.connect.enable {
      # The local.nix backup in 1Password (a Secure Note, written and read
      # through Connect): scripts/rebuild.sh saves each host's own note.
      # A declared command, so nothing outside it handles the Connect path.
      home.packages = [
        (shell.writeShellApplication {
          name = "nix-config-connect-note";
          text = ''
            exec ${pkgs.python3}/bin/python3 ${../../scripts}/onepassword-connect-note.py \
              ${escapeShellArg cfg.connect.envPath} "$@"
          '';
        })

        # Storing or deleting a credential through Connect
        # (`nix-config-connect-item put VAULT TITLE FILE`,
        # `nix-config-connect-item delete VAULT TITLE`). See
        # scripts/onepassword-connect-item.py and the onepassword skill.
        (shell.writeShellApplication {
          name = "nix-config-connect-item";
          text = ''
            exec ${pkgs.python3}/bin/python3 ${../../scripts}/onepassword-connect-item.py \
              ${escapeShellArg cfg.connect.envPath} "$@"
          '';
        })

        connectStoreToken
        connectSetToken
        connectRotate

        # Vault creation and item moves with no approval prompt, as a
        # service account whose token is read through Connect per call:
        # `nix-config-op-admin vault create NAME`, `... item move ...`.
        # See scripts/op-admin.py.
        (shell.writeShellApplication {
          name = "nix-config-op-admin";
          text = ''
            exec ${pkgs.python3}/bin/python3 ${../../scripts}/op-admin.py \
              ${escapeShellArg cfg.connect.envPath} ${
                escapeShellArg (local.onePassword.opAdminReference or "")
              } "$@"
          '';
        })

        # Only the owner can issue or retire Connect tokens and grant
        # access to vaults outside the service account's control. Keep
        # same-machine token replacement in nix-config-connect-rotate.
        (shell.writeShellApplication {
          name = "nix-config-op-owner";
          text = ''
            case "''${1-} ''${2-} ''${3-}" in
              "vault user grant" | "connect token delete") ;;
              "connect token create")
                valid_token_create() {
                  [[ $# -ge 5 && -n $1 && $1 != -* && $2 == --server &&
                     -n $3 && $3 != -* && $4 == --vault ]] || return 1
                  shift 3
                  # https://www.1password.dev/cli/reference/management-commands/connect#connect-token-create
                  # --vault is a stringArray. To restrict access, "add a comma
                  # and `r` or `w` after the vault specification."
                  while [[ $# -ge 2 && $1 == --vault ]]; do
                    [[ $2 != -* && $2 =~ ^[^,[:space:][:cntrl:]][^,[:cntrl:]]*(,[rw])?$ ]] || return 1
                    shift 2
                  done
                  [[ $# == 0 || ( $# == 2 && $1 == --expires-in && -n $2 && $2 != -* ) ]]
                }
                if ! valid_token_create "''${@:4}"; then
                  echo "usage: nix-config-op-owner connect token create NAME --server S --vault V[,r|w] [--vault ...] [--expires-in D]" >&2
                  exit 2
                fi
                if [[ -t 1 ]]; then
                  echo "Direct the issued token to private storage." >&2
                  exit 2
                fi
                ;;
              *)
                echo "usage: nix-config-op-owner vault user grant --vault VAULT --user USER [--permissions P]" >&2
                echo "       nix-config-op-owner connect token delete TOKEN --server SERVER" >&2
                exit 2
                ;;
            esac
            OP_BIOMETRIC_UNLOCK_ENABLED=true exec op "$@"
          '';
        })
      ];

      # The setup wizard writes the primary endpoint and token. Activation
      # uses them to refresh the optional Access credentials from the primary.
      home.activation.onePasswordConnectEnv = lib.hm.dag.entryAfter [ "writeBoundary" ] ''
        envPath=${escapeShellArg cfg.connect.envPath}
        if ${if setupBootstrap then "true" else "false"}; then
          printf '%s\n' 'First-generation setup: the Connect environment is written by the setup wizard.' >&2
        elif [ ! -s "$envPath" ] \
          || ! /usr/bin/grep -q '^OP_CONNECT_HOST=.' "$envPath" \
          || ! /usr/bin/grep -q '^OP_CONNECT_TOKEN=.' "$envPath"; then
          printf '%s\n' "ERROR: $envPath is missing or incomplete. Everything that reads 1Password uses Connect only; run scripts/setup-mac.sh to write it." >&2
          exit 1
        elif [ "$(/usr/bin/stat -f %Lp "$envPath")" != 600 ]; then
          printf '%s\n' "ERROR: $envPath must be mode 600." >&2
          exit 1
        else
          ${lib.optionalString travel ''
            # Commit the route policy before even a primary-only cache refresh.
            run ${connectEnvCommand} "$envPath" require-tunnel || exit 1
          ''}
          ${
            if fallbackConfigured then
              ''
                if ! run ${connectEnvCommand} "$envPath" refresh \
                  ${escapeShellArg fallbackHost} \
                  ${escapeShellArg fallbackClientId} \
                  ${escapeShellArg fallbackClientSecret}; then
                  printf '%s\n' 'WARNING: Connect fallback cache refresh failed. Keeping the existing cache.' >&2
                fi
              ''
            else
              ''
                if /usr/bin/grep -q '^OP_CONNECT_FALLBACK_' "$envPath"; then
                  run ${connectEnvCommand} "$envPath" clear-fallback
                fi
              ''
          }
        fi
      '';
    })

    (mkIf cfg.aws.enable {
      # Declared rather than cached: this file holds no credential, only the
      # profile names, regions, and the helper to run. Losing it costs a
      # rebuild, not a rotation.
      home.file.".aws/config".text = awsConfigText;

      # `aws` was absent entirely after this machine was rebuilt, and its
      # absence is not loud: `just ship` reported only "SST lock inspector
      # skipped — aws CLI not found" while the deploy failed for a different
      # reason further down.
      home.packages = [
        pkgs.awscli2
        awsCredentialProcess
      ];
    })
  ];
}
