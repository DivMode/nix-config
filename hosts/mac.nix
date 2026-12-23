{
  inputs,
  host,
  lib,
  local,
  localConfigured,
  ai,
  pkgs,
  unattended,
  ...
}:
let
  # Only the Studio hosts CI, release sockets and remote desktop access.
  isStudio = host == "example-mac";
in
{
  assertions = [
    {
      assertion = localConfigured;
      message = "Refusing to build or activate a host without an explicit absolute NIX_CONFIG_LOCAL path and --impure";
    }
  ];

  imports = [
    inputs.home-manager.darwinModules.home-manager
    inputs.nix-homebrew.darwinModules.nix-homebrew
    ../modules/darwin
  ]
  ++ lib.optionals isStudio [
    ../modules/darwin/github-runners.nix
    ../modules/darwin/release-socket.nix
    ../modules/darwin/screen-sharing.nix
  ];

  homebrew.casks = lib.optional isStudio "unifi-identity-endpoint";

  # The flake output name is independent of the computer name managed by macOS.
  environment.etc."nix-config/host".text = "${host}\n";
  # A manual recovery of the same host must invalidate a failed first
  # attempt. Only generations switched by unattended setup carry this.
  environment.etc."nix-config/unattended" = lib.mkIf (!isStudio && unattended) {
    text = "${host}\n";
  };

  # The removed local MDM server (#509) ran as this hidden service account.
  # Listing it here without a definition makes nix-darwin delete it.
  users.knownUsers = lib.optionals isStudio [ "_nix-mdm" ];
  users.knownGroups = lib.optionals isStudio [ "_nix-mdm" ];

  # Remote Login is only for FileVault unlock over SSH after a power cut.
  # The home network repo limits access to its WARP route and firewall rule
  # (ADR 0004, amended 2026-12-20). Deny all logins after boot, including
  # passwords. Preboot should be unaffected because the Data volume holding
  # /etc is still locked. Confirm with the owner's reboot test.
  services.openssh = lib.mkIf isStudio {
    enable = true;
    extraConfig = ''
      PasswordAuthentication no
      KbdInteractiveAuthentication no
      DenyUsers *
    '';
  };

  # Older backups may still contain the former selection and retirement inputs.
  appleBusiness =
    builtins.removeAttrs (local.appleBusiness or { }) [
      "studioSerial"
      "travelSerial"
      "dropBootstrap"
    ]
    // {
      enable = isStudio;
      manageOrganizationDefaults = isStudio;
    };
  nixpkgs.hostPlatform = local.system;
  system.primaryUser = local.user;

  users.users.${local.user} = {
    home = local.homeDirectory;
    shell = pkgs.zsh;
  };
  environment.shells = [ pkgs.zsh ];

  home-manager = {
    useGlobalPkgs = true;
    useUserPackages = true;
    extraSpecialArgs = {
      inherit
        inputs
        local
        ai
        isStudio
        ;
    };
    users.${local.user}.imports = [
      ../profiles/example-user.nix
    ]
    ++ lib.optional isStudio ../modules/home/ci-runner-vm.nix;
  };
}
