{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  inherit (lib) escapeShellArg getExe';

  # Releases asked for over a Unix socket. A self-hosted GitHub Actions job
  # (which runs as the runner account and holds no credentials) connects,
  # sends one commit SHA, and receives the release's output and exit status
  # (./release-socket/src/lib.rs). launchd owns the socket and starts the
  # service only when a connection arrives, so nothing stays resident between
  # releases. Which repositories and commands is machine identity, so they
  # come from the ignored local.nix, keyed by a service name:
  #
  #   releaseSockets.<name> = {
  #     repository = "/abs/path/to/canonical/checkout";
  #     worktree = "/abs/path/to/dedicated/worktree";
  #     branch = "main";
  #     command = [ "/bin/bash" "scripts/release.sh" ];
  #   };
  #
  # The service refuses a second release while one runs. It fetches the branch
  # into refs/release-socket/<worktree name>/<branch> so ordinary fetches can update
  # origin/<branch> independently. It accepts only a full SHA on the freshly
  # fetched branch, moves the dedicated worktree to that SHA and runs `command`
  # there with the SHA appended. A dirty worktree or a path that is not a
  # worktree of that repository fails the request. The client is
  # /run/current-system/sw/bin/release-socket.
  services = local.releaseSockets or { };

  package = pkgs.callPackage ./release-socket/package.nix { };
  install = getExe' pkgs.coreutils "install";

  # The runner account's group (./github-runners.nix). Only the owner and
  # runner jobs may connect, and the service directory is what enforces it:
  # owner-owned, group `_github-runner`, mode 0750, so no one else can reach
  # the socket inside. launchd gives the socket the agent user's own group
  # (the owner and `staff` on 2026-12-19, though its directory's group was
  # `_github-runner`), and Home Manager's socket options have no
  # SockPathGroup, so the socket itself is 0666.
  runnerGroup = "_github-runner";
  root = "/var/lib/release-sockets";
  directory = name: "${root}/${name}";
  log = name: "${local.homeDirectory}/Library/Logs/release-socket-${name}.log";

  # On 2026-12-19 tccd logged responsible_path=/nix/store/…/bin/release-socket
  # even with /bin/zsh waiting for it. The signed parent in ./agent-launcher.nix
  # now owns the request. This child only loads the release environment, then
  # becomes the server with the accepted socket still on stdin (Wait = false).
  #
  # The owner's tccd answers one volume request at a time, so a release waits
  # behind any permission dialog on screen: 302 seconds on 2026-12-22, behind a
  # test browser's. Keeping the service running does not help. macOS forgets the
  # answer: that day a resident service's git asked again after 48 idle minutes.
  # Full Disk Access is asked for first, from the system tccd, which kept
  # answering within 7 ms during that dialog. So that grant should avoid the
  # wait. ./mdm/privacy.nix gives it to the signed parent, but only on an
  # enrolled Mac, so this is untested.
  home = config.home-manager.users.${local.user};
  shell = import ../../lib/shell.nix { inherit pkgs; };
  serve = shell.writeShellScript "serve-release" ''
    set -e
    . ${config.system.build.setEnvironment}
    . ${home.home.sessionVariablesPackage}/etc/profile.d/hm-session-vars.sh
    ${lib.optionalString (local.cacheDirectory or null != null) ''
      # One release's temp files filled the internal volume (../home/caches.nix).
      export TMPDIR=${escapeShellArg "${local.cacheDirectory}/tmp"}
    ''}
    export PATH="$PATH:/opt/homebrew/bin:${home.xdg.dataHome}/mise/shims"
    exec ${lib.getExe package} serve "$@"
  '';

  serveArgs =
    name: service:
    [
      "${serve}"
      "--repository"
      service.repository
      "--worktree"
      service.worktree
      "--branch"
      (service.branch or "main")
      "--lock"
      "${directory name}/lock"
      "--log"
      (log name)
      "--"
    ]
    ++ service.command;

  absolute = path: builtins.isString path && lib.hasPrefix "/" path;
  invalid = lib.filterAttrs (
    name: service:
    builtins.match "[a-z][a-z0-9-]*" name == null
    || !(absolute (service.repository or null))
    || !(absolute (service.worktree or null))
    || service.worktree == service.repository
    || builtins.match "[A-Za-z0-9._/-]+" (service.branch or "main") == null
    || !(builtins.isList (service.command or null))
    || (service.command or [ ]) == [ ]
  ) services;
in
lib.mkIf (services != { }) {
  assertions = [
    {
      assertion = invalid == { };
      message = "local.releaseSockets entries need a lowercase name, absolute repository and worktree paths that differ, a plain branch name, and a non-empty command list: ${lib.concatStringsSep ", " (builtins.attrNames invalid)}";
    }
    {
      assertion = (local.githubRunners or null) != null;
      message = "local.releaseSockets needs local.githubRunners: only the runner account's jobs and the owner may connect, through that account's group";
    }
  ];

  environment.systemPackages = [ package ];

  # After account creation, before Home Manager loads the agents that bind the
  # sockets. `root` is root's, so nothing a runner job writes can redirect
  # root's install; each service directory is the owner's, and the runner
  # group may only traverse it.
  system.activationScripts.launchd.text = lib.mkBefore ''
    ${install} -d -m 0755 -o root -g wheel ${root}
    ${lib.concatMapStrings (name: ''
      ${install} -d -m 0750 -o ${escapeShellArg local.user} -g ${runnerGroup} ${escapeShellArg (directory name)}
    '') (builtins.attrNames services)}
  '';

  home-manager.users.${local.user} = {
    # An agent, not a daemon: the command needs what only the owner's login
    # session reaches, the `gh` login in the login Keychain and checkouts on
    # the external data volume, which privacy protection refuses a background
    # daemon (see ./github-runners.nix). The runners' JIT registrations come
    # from a login agent too, so no release could be asked for without it.
    launchd.agents = lib.mapAttrs' (
      name: service:
      lib.nameValuePair "release-socket-${name}" {
        enable = true;
        config = {
          ProgramArguments = serveArgs name service;
          Sockets.Listeners = {
            SockPathName = "${directory name}/release.sock";
            # The 0750 directory controls access. 0666 lets the runner use the owner's socket.
            SockPathMode = 438;
          };
          inetdCompatibility.Wait = false;
          # A release waits behind nobody's agents. Without this, launchd ran it
          # as spawn type daemon (3): on 2026-12-22, 754 of 797 process samples
          # of one release read priority 20 (ps -o pri), while agent work and
          # runner jobs ran at 31 (./github-runners.nix).
          ProcessType = "Interactive";
          # The service writes its own log; this catches a shell that fails
          # before the service starts.
          StandardErrorPath = log name;
        };
      }
    ) services;
  };
}
