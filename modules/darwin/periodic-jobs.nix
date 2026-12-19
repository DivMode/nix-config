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

  # nix-darwin installs every enabled plist in these, both the ones it
  # generates from `launchd.*` (named `org.nixos.<name>.plist`) and any
  # written there directly, so their text is what launchd will load. Each
  # set is its own directory, so a daemon and an agent may share a name.
  plistSets = with config.environment; [
    launchDaemons
    launchAgents
    userLaunchAgents
  ];
  scheduledText =
    text:
    text != null
    && (
      lib.hasInfix "<key>StartInterval</key>" text || lib.hasInfix "<key>StartCalendarInterval</key>" text
    );
  darwinJobs = lib.concatMap (
    plists:
    map (file: lib.removePrefix "${config.launchd.labelPrefix}." (lib.removeSuffix ".plist" file)) (
      lib.attrNames (
        lib.filterAttrs (_: plist: plist.enable && scheduledText (plist.text or null)) plists
      )
    )
  ) plistSets;
  # Home Manager writes its agents itself, from `launchd.agents`.
  scheduled =
    service: (service.StartInterval or null) != null || (service.StartCalendarInterval or null) != null;
  homeJobs = lib.concatMap (
    user:
    lib.attrNames (lib.filterAttrs (_: job: job.enable && scheduled job.config) user.launchd.agents)
  ) (lib.attrValues config.home-manager.users);
  jobs = darwinJobs ++ homeJobs;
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
