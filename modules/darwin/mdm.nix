{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  account = "_nix-mdm";
  state = "/private/var/lib/nix-mdm";
  public = "${state}-public";
  inbox = "${local.homeDirectory}/.local/state/nix-mdm/inbox";
  privacy = "/private/var/lib/nix-agent/signing/privacy.mobileconfig";
  host = "127.0.0.1";
  http = "${host}:9440";
  tls = "${host}:9443";
  webhookPort = "9441";
  syncLog = "/var/log/nix-mdm-sync.log";
  # launchd opens a job's log as its UserName, which cannot create files in
  # /var/log ("Unable to open stdout path ... Permission denied" in launchd's
  # log, 2026-12-19). The service user owns this directory instead.
  serviceLogs = "/var/log/nix-mdm";
  # When the last activation sync succeeded. World-readable, so the
  # unprivileged rebuild.sh can check it last.
  syncDone = "${public}/sync-succeeded";

  tools = pkgs.callPackage ./mdm/tools.nix { };
  mdm = lib.getExe (pkgs.callPackage ./mdm/package.nix { });
  path = "${
    lib.makeBinPath [
      pkgs.openssl
      tools.mdmutil
    ]
  }:/usr/bin:/bin";
  install = lib.getExe' pkgs.coreutils "install";
  shell = import ../../lib/shell.nix { inherit pkgs; };
  syncGate = shell.writeShellScript "nix-mdm-sync-gate" (builtins.readFile ./mdm/sync-gate.sh);
  syncRun = shell.writeShellScript "nix-mdm-activation-sync" ''
    umask 077
    cd ${state} || exit 1
    # Ghostunnel loads its certificate at start; restart it only after renewal.
    if [ -e server.renewed ]; then
      /bin/launchctl kickstart -k system/org.nixos.nix-mdm-tls && /bin/rm server.renewed
    fi
    PATH=${path} exec ${mdm} sync ${http} ${tls} ${privacy}
  '';
  inherit (import ../../lib/launchd.nix) waitForStore;

  # inetd compatibility can attach all three standard descriptors to the
  # accepted socket. Keep diagnostics local even in that case.
  webhook = shell.writeShellScript "nix-mdm-webhook" ''
    exec ${mdm} webhook ${http} ${tls} ${privacy} 2>>${syncLog}
  '';

  # Read as the service user after launchd drops privileges. No credentials
  # in the job plist, program arguments or Nix store.
  nano = shell.writeShellScript "start-nanomdm" ''
    set -eu
    NANOMDM_API=$(<api-key)
    NANOMDM_WEBHOOK_HMAC_KEY=$(<webhook-key)
    export NANOMDM_API NANOMDM_WEBHOOK_HMAC_KEY
    exec ${lib.getExe tools.nanomdm} -listen ${http} -storage filekv -storage-dsn data \
      -ca device.pem -webhook-url http://${host}:${webhookPort}/
  '';
  daemon = name: args: {
    serviceConfig = {
      UserName = account;
      GroupName = account;
      WorkingDirectory = state;
      Umask = 63;
      KeepAlive = true;
      ProgramArguments = waitForStore args;
      StandardErrorPath = "${serviceLogs}/${name}.log";
      StandardOutPath = "${serviceLogs}/${name}.log";
    };
  };
in
{
  users = {
    users.${account} = {
      createHome = false;
      description = "Local MDM service";
      gid = config.users.groups.${account}.gid;
      home = "${state}/data";
      shell = "/usr/bin/false";
      uid = 534;
    };
    groups.${account}.gid = 534;
    knownUsers = [ account ];
    knownGroups = [ account ];
  };

  # The private directory stays 0700. The service can traverse it to reach
  # its database and group-readable inputs, without listing root's files.
  system.activationScripts.launchd.text = lib.mkBefore ''
    (
      set -e
      umask 077
      ${install} -d -o root -g wheel -m 0700 ${state}
      /bin/chmod +a "group:${account} allow search" ${state}
      ${install} -d -o ${account} -g ${account} -m 0700 ${state}/data
      ${install} -d -o root -g wheel -m 0755 ${public}
      ${install} -d -o ${account} -g ${account} -m 0700 ${serviceLogs}
      cd ${state}
      PATH=${path} ${mdm} prepare ${public} ${lib.escapeShellArg inbox} \
        ${lib.escapeShellArg local.user} ${account} \
        https://${tls}/mdm ${tools.intermediate} ${tools.root}
    )
  '';

  launchd.daemons = {
    nix-mdm-server = daemon "server" [ "${nano}" ];
    nix-mdm-tls = daemon "tls" [
      (lib.getExe pkgs.ghostunnel)
      "server"
      "--listen"
      tls
      "--target"
      http
      "--cert"
      "server.pem"
      "--key"
      "server.key"
      "--disable-authentication"
    ];
    nix-mdm-sync.serviceConfig = {
      WorkingDirectory = state;
      Umask = 63;
      EnvironmentVariables.PATH = path;
      ProgramArguments = waitForStore [ "${webhook}" ];
      Sockets.Listeners = {
        SockNodeName = host;
        SockServiceName = webhookPort;
        SockFamily = "IPv4";
        SockType = "stream";
      };
      inetdCompatibility.Wait = false;
      StandardErrorPath = syncLog;
    };
    # Without push, queued commands wait for the next check-in, expected at
    # boot. Queue anything missing as early as possible in each boot.
    nix-mdm-boot.serviceConfig = {
      WorkingDirectory = state;
      Umask = 63;
      EnvironmentVariables.PATH = path;
      ProgramArguments = waitForStore [
        mdm
        "sync"
        http
        tls
        privacy
      ];
      RunAtLoad = true;
      StandardErrorPath = syncLog;
    };
  };

  # Both daemons and the launcher's final profile now exist. A failure leaves
  # the delivery pending for the next activation or TokenUpdate. Only a
  # success is recorded; rebuild.sh fails without it once its other steps
  # are done.
  system.activationScripts.postActivation.text = ''
    ${syncGate} record ${syncDone} ${syncLog} ${syncRun}
  '';
  environment.systemPackages = [
    (shell.writeShellScriptBin "nix-config-mdm-sync-check" ''
      exec ${syncGate} check ${syncDone} ${syncLog} "$@"
    '')
  ];
}
