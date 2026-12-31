{
  config,
  lib,
  pkgs,
  ...
}:
let
  # The owner forbids timers and pollers standing in for events (2026-12-19).
  # Every launchd job here that runs on a schedule is on this list, each with
  # its reason; a new one fails evaluation until it is either driven by its
  # event instead or added here with a reason the owner accepts.
  # Keep the kind and full installed name together. The three launchd
  # directories can each contain a plist with the same name.
  allowed = {
    "system daemon org.nixos.chrome-managed-policy" =
      "macOS wipes Chrome's managed policy without notice, after a one-shot would have run.";
    "system daemon org.nixos.fseventsd-guard" =
      "fseventsd's runaway heap (FB25046068) raises no event before it exhausts swap.";
    "system daemon org.nixos.fseventsd-guard-evidence" =
      "Saves the evidence the guard requests, on the guard's minute.";
    "system daemon org.nixos.launchd-ports-guard" =
      "launchd reports a full port table only when it can no longer start anything.";
    "system daemon org.nixos.nix-gc" =
      "Weekly Nix store collection bounds the store. Nothing else triggers it.";
    "user agent org.nix-community.home.agy-update" =
      "Google's updater for agy has no update event to react to.";
    "user agent org.nix-community.home.mount-network-shares" =
      "An SMB mount drops silently on sleep, server reboot or Wi-Fi loss.";
    "user agent org.nix-community.home.prune-caches" =
      "Nightly cleanup and hourly low-space checks on the Studio. Build caches can fill the disk between nights.";
    "user agent org.nix-community.home.volume-watch" =
      "macOS reports nothing when files on the external drive stop opening.";
  };
  # Check approval first so evaluating the assertion need not build an
  # approved job's source just to discover that it has a schedule.
  check = name: scheduled: lib.optional (lib.trim (allowed.${name} or "") == "" && scheduled) name;

  # nix-darwin renders launchd.*.serviceConfig into these same files.
  # An explicit source overrides the default generated from text. Read
  # writeText inputs directly to avoid building them during evaluation.
  scheduledPlist =
    source:
    let
      text =
        if source ? text && source == pkgs.writeText source.name source.text then
          source.text
        else
          builtins.readFile source;
    in
    lib.hasInfix "<key>StartInterval</key>" text
    || lib.hasInfix "<key>StartCalendarInterval</key>" text;
  plistJobs =
    kind: files:
    lib.concatMap (
      file:
      check "${kind} ${lib.removeSuffix ".plist" (baseNameOf file.target)}" (
        file.enable && scheduledPlist file.source
      )
    ) (lib.attrValues files);

  # Home Manager installs its own agents and can also place raw plists
  # directly in the user's LaunchAgents directory through home.file.
  homeJobs =
    user:
    let
      scheduled =
        job: job.enable && (job.config.StartInterval != null || job.config.StartCalendarInterval != null);
      plists = lib.filterAttrs (
        _: file: dirOf file.target == "Library/LaunchAgents" && lib.hasSuffix ".plist" file.target
      ) user.home.file;
    in
    lib.concatMap (job: check "user agent ${job.config.Label}" (scheduled job)) (
      lib.attrValues user.launchd.agents
    )
    ++ plistJobs "user agent" plists;
  unlisted =
    with config.environment;
    plistJobs "system daemon" launchDaemons
    ++ plistJobs "system agent" launchAgents
    ++ plistJobs "user agent" userLaunchAgents
    ++ lib.concatMap homeJobs (lib.attrValues config.home-manager.users);
in
{
  assertions = [
    {
      assertion = unlisted == [ ];
      message = "Periodic launchd jobs are forbidden (no timers or pollers standing in for events): ${lib.concatStringsSep ", " unlisted}. Trigger the job from its event, or add it to modules/darwin/periodic-jobs.nix with a one-line reason.";
    }
  ];
}
