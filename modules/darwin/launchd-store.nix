# Every launchd job here starts a program from the Nix store through
# lib/launchd.nix: one whose program is a /nix/store path can't start before
# the Nix volume mounts, and launchd then never retries it (see that file).
{ config, lib, ... }:
let
  inherit (import ../../lib/launchd.nix) launchers;
  direct =
    kind: jobs:
    lib.mapAttrsToList (name: _: "${kind}.${name}") (
      lib.filterAttrs (
        _: job:
        let
          service = job.serviceConfig;
          arguments =
            lib.optional (service.Program != null) service.Program
            ++ lib.optionals (service.ProgramArguments != null) service.ProgramArguments;
          # ./job-names.nix puts a launcher in front. It doesn't wait, so the
          # rule is about the command it starts.
          program = lib.findFirst (argument: !lib.hasPrefix "${launchers}/" argument) "" arguments;
        in
        lib.hasPrefix "/nix/store/" program
      ) jobs
    );
  offenders =
    direct "launchd.daemons" config.launchd.daemons
    ++ direct "launchd.agents" config.launchd.agents
    ++ direct "launchd.user.agents" config.launchd.user.agents;
in
{
  assertions = [
    {
      assertion = offenders == [ ];
      message = "These launchd jobs start a /nix/store program directly, so they can't start before the Nix volume mounts at boot: ${lib.concatStringsSep ", " offenders}. Start them through lib/launchd.nix.";
    }
  ];
}
