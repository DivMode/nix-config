{ config, lib, ... }:
let
  # The owner forbids timers and pollers standing in for events (2026-12-19).
  # Every launchd job here that runs on a schedule is on this list, each with
  # its reason; a new one fails evaluation until it is either driven by its
  # event instead or added here with a reason the owner accepts.
  allowed = {
    agy-update = "Google's own updater for agy; there is no update event to react to.";
    baredeck-delivery = "A known poller (a separate thread is replacing it); listed so this check lands first.";
    chrome-managed-policy = "macOS wipes Chrome's managed policy without notice, after a one-shot would have run.";
    fseventsd-guard = "fseventsd's runaway heap (FB25046068) raises no event before it exhausts swap.";
    fseventsd-guard-evidence = "Saves the evidence the guard requests, on the guard's minute.";
    mount-network-shares = "An SMB mount drops silently on sleep, server reboot or Wi-Fi loss.";
    nix-gc = "Weekly Nix store collection bounds the store; nothing else triggers it.";
    prune-caches = "Nightly build-cache pruning bounds disk use; nothing else triggers it.";
  };

  scheduled =
    service: (service.StartInterval or null) != null || (service.StartCalendarInterval or null) != null;
  timed = jobs: lib.attrNames (lib.filterAttrs (_: job: scheduled job) jobs);
  jobs =
    timed (lib.mapAttrs (_: job: job.serviceConfig) config.launchd.daemons)
    ++ timed (lib.mapAttrs (_: job: job.serviceConfig) config.launchd.agents)
    ++ timed (lib.mapAttrs (_: job: job.serviceConfig) config.launchd.user.agents)
    ++ lib.concatMap (
      user:
      timed (lib.mapAttrs (_: job: job.config) (lib.filterAttrs (_: job: job.enable) user.launchd.agents))
    ) (lib.attrValues config.home-manager.users);
  unlisted = lib.filter (name: !(allowed ? ${name})) jobs;
in
{
  assertions = [
    {
      assertion = unlisted == [ ];
      message = "Periodic launchd jobs are forbidden (no timers or pollers standing in for events): ${lib.concatStringsSep ", " unlisted}. Trigger the job from its event, or add it to modules/darwin/periodic-jobs.nix with a one-line reason.";
    }
  ];
}
