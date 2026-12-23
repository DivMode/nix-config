{ lib, pkgs, ... }:
let
  # macOS asks for an administrator's password through named "rights" that
  # authd evaluates. OrbStack Helper stopped the travel Mac's unattended setup
  # that way in December 2026 (com.apple.ServiceManagement.blesshelper, authd,
  # 06:40:50 UTC, right after ../home/orbstack.nix ran `orb config`). The owner
  # wants no such box on either Mac. This gives an administrator's programs
  # little that is new: ./sudo.nix already lets them become root without a
  # password. docs/operations/mdm.md lists the exceptions.
  #
  # The program reads the rights from this Mac's own copy of Apple's list, so
  # rights Apple adds or drops need no change here. It leaves the rights that
  # apps added alone: the helpers of Xcode and UniFi Endpoint compare theirs with
  # a built-in copy and write that back (AuthorizationRightGet and
  # AuthorizationRightSet in their programs, December 2026). It puts
  # `is-admin`, Apple's rule for "an administrator is logged in", in front of
  # each right that would only ask for an administrator's password.
  #
  # It relies on this in Apple's authd, tag Security-61901.120.67
  # (https://github.com/apple-oss-distributions/Security/tree/Security-61901.120.67/OSX/authd).
  # The messages quoted here are also in the authd of macOS 27.0.1:
  # - Rights change one at a time. server.m refuses a shared rule such as
  #   `authenticate-admin` ("rule is prohibited"), and engine.m a right whose
  #   name is empty or ends in a dot ("Not allowed to set wild card rules").
  #   So nothing here can change a rule that login or the screen lock shares.
  # - engine.m checks a change against `config.modify.`, whose first rule is
  #   `is-root`: root gets no dialog and needs no login session.
  # - `is-admin` tests who owns the login session, not the process
  #   (engine_create). A daemon has none: `launchctl print system` shows "uid
  #   unset", so CI jobs under ./github-runners.nix gain nothing.
  # - server.m always refuses com.apple.trust-settings.admin, and engine.m
  #   ignores the database for it.
  #
  # No profile can set a right: apple/device-management release 27.3 has no
  # payload for it. A macOS update can restore Apple's rules, so every
  # activation checks.
  openRights = pkgs.rustPlatform.buildRustPackage {
    pname = "nix-config-authorization-rights";
    version = "0.1.0";
    src = ./authorization-rights;
    cargoLock.lockFile = ./authorization-rights/Cargo.lock;
    meta.mainProgram = "nix-config-authorization-rights";
  };
in
{
  # Before Home Manager's fragment, whose steps can make such a request, as
  # OrbStack's did.
  # The program prints its own warning. A box that comes back must not stop a
  # setup.
  system.activationScripts.postActivation.text = lib.mkBefore ''
    ${lib.getExe openRights} || true
  '';
}
