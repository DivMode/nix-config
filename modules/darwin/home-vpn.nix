# The travel Mac's own way home: a WireGuard tunnel to the home router, always on.
# It carries only `addresses`, so everything else stays on the network the Mac is
# on. Cloudflare WARP stays as the second way: some networks drop WireGuard, and
# WARP needs a server at home that can hang.
#
# Not nix-darwin's networking.wg-quick: it looks the router's name up once, so a new
# home address, or no network at boot, would leave the tunnel down until a restart.
{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  vpn = local.homeVpn or null;
  launchd = import ../../lib/launchd.nix;
  shell = import ../../lib/shell.nix { inherit pkgs; };
  home = config.home-manager.users.${local.user};
  keyFile = "${home.xdg.configHome}/nix-config/home-vpn.key";

  # Activation never reads 1Password (../home/secrets.nix), so a login job does, and
  # the daemon waits for the file.
  writeKey = shell.writeShellApplication {
    name = "home-vpn-key";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.diffutils
    ];
    text = ''
      file=${lib.escapeShellArg keyFile}
      key="$(${pkgs.python3}/bin/python3 ${../../scripts}/onepassword-connect-read.py \
        ${lib.escapeShellArg home.nixConfig.secrets.onePassword.connect.envPath} \
        ${lib.escapeShellArg vpn.keyReference})"
      if [[ ! $key =~ ^[A-Za-z0-9+/]{43}=$ ]]; then
        echo "the VPN key read from 1Password is not a WireGuard key" >&2
        exit 1
      fi
      mkdir -p "$(dirname "$file")"
      umask 077
      next="$(mktemp "$file.XXXXXX")"
      trap 'rm -f "$next"' EXIT
      printf '%s\n' "$key" > "$next"
      cmp -s "$next" "$file" || mv "$next" "$file"
    '';
  };

  # launchd starts this again whenever it ends.
  tunnel = shell.writeShellApplication {
    name = "home-vpn";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.wireguard-go
      pkgs.wireguard-tools
    ];
    text = ''
      key=${lib.escapeShellArg keyFile}
      peer=${lib.escapeShellArg vpn.routerPublicKey}
      if [[ ! -s $key ]]; then
        echo "waiting for the key from 1Password" >&2
        exit 1
      fi

      # macOS picks the interface's number and wireguard-go writes it here.
      mkdir -p /var/run/wireguard
      export WG_TUN_NAME_FILE=/var/run/wireguard/home-vpn.name
      rm -f "$WG_TUN_NAME_FILE"
      wireguard-go --foreground utun &
      daemon=$!
      nap=
      trap '
        kill "$daemon" ''${nap:+"$nap"} 2>/dev/null || true
        wait "$daemon" 2>/dev/null || true
        rm -f "$WG_TUN_NAME_FILE"
      ' EXIT
      trap 'exit 0' TERM INT
      tries=30
      until [[ -s $WG_TUN_NAME_FILE ]] && wg show "$(<"$WG_TUN_NAME_FILE")" >/dev/null 2>&1; do
        if ! kill -0 "$daemon" 2>/dev/null || ((--tries == 0)); then
          echo "wireguard-go did not start" >&2
          exit 1
        fi
        sleep 1
      done
      tun=$(<"$WG_TUN_NAME_FILE")

      wg set "$tun" peer "$peer" \
        allowed-ips ${lib.escapeShellArg (lib.concatMapStringsSep "," (ip: "${ip}/32") vpn.addresses)}
      # 1280 fits through every network that carries IPv6.
      /sbin/ifconfig "$tun" inet ${lib.escapeShellArg "${vpn.address}/32"} \
        ${lib.escapeShellArg vpn.address} mtu 1280 up
      ${lib.concatMapStrings (ip: ''
        /sbin/route -q -n add -inet ${lib.escapeShellArg "${ip}/32"} -interface "$tun" >/dev/null
      '') vpn.addresses}
      unknown=
      # The router answers at least every three minutes. When it doesn't, look its
      # name up again: the home address may have changed, or the network just came up.
      while kill -0 "$daemon" 2>/dev/null; do
        last=$(wg show "$tun" latest-handshakes | cut -f2)
        if (($(date +%s) - last > 180)); then
          # Switching the keepalive off and on makes it call the router at once. An
          # unknown name changes nothing, so the last address stays in use.
          if wg set "$tun" private-key "$key" peer "$peer" \
            endpoint ${lib.escapeShellArg vpn.router} persistent-keepalive 0 2>/dev/null; then
            wg set "$tun" peer "$peer" persistent-keepalive 25
            unknown=
          elif [[ -z $unknown ]]; then
            echo "$(date -u +%FT%TZ) cannot look up the router's name; trying again every 20 seconds" >&2
            unknown=1
          fi
        fi
        sleep 20 &
        nap=$!
        wait "$nap"
      done
      echo "wireguard-go ended" >&2
      exit 1
    '';
  };
in
{
  config = lib.mkIf (vpn != null) {
    environment.systemPackages = [ pkgs.wireguard-tools ];

    home-manager.users.${local.user}.launchd.agents.home-vpn-key = {
      enable = true;
      config = {
        ProgramArguments = [ (lib.getExe writeKey) ];
        RunAtLoad = true;
        KeepAlive.SuccessfulExit = false;
        ThrottleInterval = 60;
        ProcessType = "Background";
        StandardErrorPath = "${home.home.homeDirectory}/Library/Logs/home-vpn-key.log";
      };
    };

    launchd.daemons.home-vpn.serviceConfig = {
      ProgramArguments = launchd.waitForStore [ (lib.getExe tunnel) ];
      RunAtLoad = true;
      KeepAlive = true;
      ThrottleInterval = 30;
      StandardErrorPath = "/var/log/home-vpn.log";
    };
  };
}
