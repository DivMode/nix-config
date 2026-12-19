{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  inherit (lib) escapeShellArg escapeShellArgs getExe';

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
  # For each connection the service refuses anything but a full SHA on
  # origin/<branch> (fetched fresh), refuses a second release while one runs,
  # moves the dedicated worktree to the SHA (a dirty one, or a path that is
  # not a worktree of that repository, fails the request instead of being
  # overwritten) and runs `command` there with the SHA appended. The client
  # is /run/current-system/sw/bin/release-socket.
  services = local.releaseSockets or { };

  package = pkgs.callPackage ./release-socket/package.nix { };
  install = getExe' pkgs.coreutils "install";
  shell = import ../../lib/shell.nix { inherit pkgs; };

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

  # The service process for one connection. It runs the binary through the
  # system profile and stays its parent instead of exec'ing it. macOS privacy
  # protection attributes file access to the process launchd started: a
  # store-path binary there is a new identity whenever it is rebuilt, and on
  # 2026-12-19 the first request raised a removable-volume prompt for
  # `/nix/store/...-release-socket-0.1.0/bin/release-socket` that held `git`
  # in the kernel until someone answered it. A script from ../../lib/shell.nix
  # keeps that process the repository's shell, the interpreter the scheduled
  # commands (../home/scheduled-commands.nix) run on the external volume
  # without a prompt. It also keeps the plist unchanged when only the binary
  # changes, so a rebuild does not reload the agent under a running release.
  # The connection is standard input and output (inetdCompatibility,
  # Wait = false), inherited by the binary.
  serveScript =
    name: service:
    shell.writeShellScript "release-socket-${name}" (
      escapeShellArgs (
        [
          "/run/current-system/sw/bin/release-socket"
          "serve"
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
        ++ service.command
      )
      + "\n"
    );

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
    #
    # launchd starts the agent with a bare environment. A non-interactive zsh
    # reads /etc/zshenv (nix-darwin's PATH) and ~/.zshenv (Home Manager's
    # session variables and the mise shims), the environment an agent's own
    # shell runs the same commands in; it execs the script, which inherits
    # that environment.
    launchd.agents = lib.mapAttrs' (
      name: service:
      lib.nameValuePair "release-socket-${name}" {
        enable = true;
        config = {
          ProgramArguments = [
            "/bin/zsh"
            "-c"
            "exec ${serveScript name service}"
          ];
          Sockets.Listeners = {
            SockPathName = "${directory name}/release.sock";
            # 0666, written in decimal because property lists have no octal.
            # Access is decided by the directory above.
            SockPathMode = 438;
          };
          inetdCompatibility.Wait = false;
          # The service writes its own log; this catches a shell that fails
          # before the service starts.
          StandardErrorPath = log name;
        };
      }
    ) services;
  };
}
