{
  inputs,
  host,
  lib,
  local,
  localConfigured,
  ai,
  pkgs,
  ...
}:
let
  # Only the Studio owns the MDM server and the shared GitHub runner names.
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
    ../modules/darwin/mdm.nix
    ../modules/darwin/release-socket.nix
  ];

  # The flake output name is independent of the computer name managed by macOS.
  environment.etc."nix-config/host".text = "${host}\n";
  # The Studio owns both blueprints. Only the travel sync needs a signed package.
  appleBusiness = (local.appleBusiness or { }) // {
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
