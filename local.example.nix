{
  # Copy this file to the ignored local.nix and replace every placeholder.
  # Omit host for example-mac. For the travel Mac, uncomment this line and omit
  # githubRunners, ciRunnerVms, releaseSockets and repositoryAudit entirely.
  # host = "travel-mac";
  # Also uncomment this on a MacBook. Setup sets it automatically.
  # laptop = true;
  user = "replace-me";
  system = "aarch64-darwin";
  homeDirectory = "/Users/replace-me";

  # Git identity is machine-local so the public repository stays generic.
  # The email still appears in commits and the evaluated Nix store; it is not
  # a secret. The signing key is an SSH public key, never a private key.
  git = {
    name = "replace-me";
    email = "replace-me@example.invalid";
    # Structurally valid public-only placeholder so generic flake checks work.
    signingKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    # Reference only: the matching private key is read through Connect.
    signingKeyReference = "op://Automation/Git signing/private key?ssh-format=openssh";
  };

  # Project directories. Each attribute name becomes a Zsh function that changes
  # into the directory and starts Codex there, plus an entry in the `p`
  # jump function. Private repository names belong here rather than in the
  # public modules, which is why this file is ignored by Git.
  #
  # The name must be a valid shell function name and must not shadow a builtin;
  # modules/home/projects.nix asserts both at evaluation time.
  projects = {
    example-project = "/Users/replace-me/Developer/example-project";
    # This repository's own checkout. Required whenever publicProjects is
    # non-empty: the private-name guard runs from it.
    nixconfig = "/Users/replace-me/Developer/nix-config";
  };

  # Extra strings scripts/check-private-names.sh must keep out of this public
  # repository. It already derives a denylist from the fields above — the user,
  # the host, the home directory, the Git identity, every project name and path,
  # and every vault named below — so this is only for anything else private that
  # could be typed into a comment by mistake.
  privateTerms = [ ];

  # The opposite of privateTerms: terms the guard's derivation picks up from the
  # fields above that are NOT actually private, and so may appear in tracked
  # files. Use it only for names that would mean nothing to a stranger reading
  # this public repository — a generic vault name, say. Anything identifying a
  # person, employer, client, host, or private path belongs in privateTerms.
  publicTerms = [ ];

  # Names of entries in `projects` above whose repositories are public on
  # GitHub, like this one. The private-name guard (scripts/check-private-names.sh
  # and the `gh` wrapper) then protects each of them: the pre-commit and
  # pre-push hooks that scripts/install-hooks.sh installs into every checkout
  # listed here, and the text `gh` posts to them. A listed project's own name is
  # no longer private; its checkout path still is. `nixconfig` is always public
  # whether listed or not. Omit, or leave empty, for no public repository but
  # this one.
  publicProjects = [ "example-project" ];

  # The vault holding this host's local.nix Secure Note that
  # scripts/rebuild.sh saves through Connect. Read from here rather than
  # hard-coded, which keeps a private vault name out of the tracked scripts;
  # scripts/setup-mac.sh finds the note by title in any vault it can see.
  onePassword.vault = "ExampleVault";

  # The 1Password Connect server every 1Password read on this Mac goes
  # through, and the item holding its access token. Names, not values: the
  # token itself lives only in the 0600 Connect env file the setup writes.
  # Prefer item IDs over titles; IDs survive retitling.
  onePassword.connectReference = "op://ExampleVault/bbbbbbbbbbbbbbbbbbbbbbbbbb/access-token";
  onePassword.connectHost = "http://198.51.100.10:8091";
  # The HTTPS replica behind Cloudflare Access is required for managed
  # travel enrollment. Set all three in local.nix. Home Manager refreshes
  # the Access fields from the primary when reachable.
  # onePassword.connectFallbackHost = "https://connect-fallback.example.com";
  # onePassword.connectFallbackClientIdReference = "op://ExampleVault/dddddddddddddddddddddddddd/client-id";
  # onePassword.connectFallbackClientSecretReference = "op://ExampleVault/dddddddddddddddddddddddddd/client-secret";
  # The Connect server's name in 1Password, which `op connect` administration
  # takes (`nix-config-connect-rotate` issues tokens for it).
  onePassword.connectServer = "example-connect";
  # Item holding the vault-admin service account token (`nix-config-op-admin
  # setup` prints it). Optional.
  onePassword.opAdminReference = "op://ExampleVault/cccccccccccccccccccccccccc/credential";

  # AWS profiles resolved from 1Password at call time via credential_process.
  # `item` is a TITLE passed as an argument to `op item get`, so punctuation
  # that an op:// reference would reject is fine here. No key is stored.
  onePassword.awsProfiles = {
    example-dev = {
      vault = "ExampleVault";
      item = "Example AWS Access Key (Dev)";
      region = "us-west-2";
    };
  };

  # The oMLX API key (modules/home/omlx.nix): read through Connect at login
  # and written into ~/.omlx/settings.json. The one key every oMLX client
  # uses. Omit to leave oMLX's settings to its own setup window. Keep it as
  # the password of a Login item whose websites are the admin page
  # (http://127.0.0.1:8000/admin), so the browser extension fills the login.
  onePassword.omlxApiKeyReference = "op://ExampleVault/dddddddddddddddddddddddddd/password";

  # The connector token of the Cloudflare Tunnel that leads to the speech
  # server (modules/home/speech-server.nix). Omit to run neither.
  # onePassword.speechTunnelTokenReference = "op://ExampleVault/Speech tunnel/credential";

  # Optional Apple Business API item (no field suffix). Omit or set to null
  # to leave the integration dormant even on a host that enables it.
  # onePassword.appleBusinessApiReference = "op://ExampleVault/Apple Business API";
  # Studio only. Item references without a field suffix, never the credentials.
  # onePassword.installerSigningReference = "op://ExampleVault/Installer signing";
  # onePassword.travelBootstrapReference = "op://ExampleVault/Travel enrollment";
  # onePassword.travelWarpReference = "op://ExampleVault/Travel network";
  # The Studio renders the privacy profile before the travel Mac signs its first launcher.
  # onePassword.travelLauncherReference = "op://ExampleVault/Travel launcher";

  # Mini only: the WireGuard tunnel to the home router
  # (modules/darwin/home-vpn.nix). `address` is this Mac's in the tunnel and
  # `addresses` are the only ones that go through it.
  # homeVpn = {
  #   router = "home.example.com:51820";
  #   routerPublicKey = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
  #   keyReference = "op://ExampleVault/ffffffffffffffffffffffffff/credential";
  #   address = "192.0.2.10";
  #   addresses = [ "198.51.100.66" ];
  # };
  # appleBusiness.bootstrapUrl = "https://example.invalid/releases/1.1.1/installer.pkg";
  # appleBusiness.bootstrapRepository = "https://example.invalid/nix-config.git";
  # appleBusiness.bootstrapSha256 = "0000000000000000000000000000000000000000000000000000000000000000";

  # A UniFi Network Integration API key (modules/home/baredeck.nix): read
  # through Connect at login and written, mode 0600, to the file BareDeck's
  # UniFi plugin reads (its `api_key_file`). Omit for no UniFi key file.
  # onePassword.unifiApiKeyReference = "op://ExampleVault/eeeeeeeeeeeeeeeeeeeeeeeeee/credential";

  # Where browser downloads land. modules/darwin/chrome.nix declares it as a
  # mandatory Chrome policy, modules/darwin/dock.nix pins it as a stack, and
  # modules/home/downloads.nix creates local directories, never mountpoints.
  #
  # Choose an always-available location for reliable downloads: the policy
  # names one static destination, with no fallback while a volume is offline.
  # A path under /Volumes requires its actual volume to be mounted. Activation
  # leaves unavailable volumes untouched and continues setup; it does not
  # create a local substitute, change permissions, or mount a share itself.
  # SMB mounting belongs to network-shares.nix. The travel Mac ignores this and
  # uses ~/Downloads (flake.nix).
  downloadsDirectory = "/Volumes/ExampleDisk/Downloads";

  # Where package and tool caches go (Bun, NuGet, Playwright, Puppeteer, uv,
  # Homebrew downloads, Cargo, rustup, and XDG_CACHE_HOME).
  # modules/home/caches.nix creates the subdirectories and exports the
  # variables. Same rule as downloads: a path that is always present. Omit or
  # set to null to keep every default.
  cacheDirectory = "/Volumes/ExampleDisk/Caches";

  # Chrome profile DIRECTORY (Default, "Profile 3", ...) whose signed-in X and
  # Reddit sessions Agent-Reach's backends read (modules/home/agent-reach).
  # Names are under "profile.info_cache" in Chrome's Local State file. Null
  # lets each backend take the first profile with cookies, Default first.
  agentReach.chromeProfile = null;

  # "Start up when power is connected: Always" (modules/darwin/power.nix).
  # On either desktop, true boots the Mac when AC returns, even after a
  # normal shutdown. Without that capability, activation enables restart
  # after power failure alone. Omit for false.
  power.startOnPowerConnect = false;

  # Open the T3 Code desktop app, and with it this machine's T3 server and T3
  # Connect, at every login (modules/home/login-apps.nix). The travel Mac needs
  # true: only then does it get linked to the Studio. Omit for false.
  t3Code.startAtLogin = false;
  # Studio only. Supply non-secret instructions for the manual workflows.
  # These are readable by local users in the Nix store. Keep them out of Git.
  # repositoryAudit = {
  #   rules = "..."; review = "..."; group = "..."; ship = "...";
  #   tasks = {
  #     compute-usage = "..."; runtime-performance = "..."; agent-evals = "...";
  #     repository-audit = "..."; app-costs = "..."; backlog-triage = "...";
  #     test-quality = "..."; ci-performance = "...";
  #   };
  # };

  # One-shot move of ~/.t3 from the desktop app's server to T3's background
  # service (modules/home/t3-service-handoff.nix, docs/operations/t3-host.md).
  # It waits for a moment when no thread is live, at most maxWaitHours, then
  # quits the app, installs the service and reopens the app as a client, or
  # rolls back. A new `id` arms it again. Omit (null) to leave it off.
  t3Code.serviceHandoff = null;
  # t3Code.serviceHandoff = { id = "2026-01-01"; maxWaitHours = 48; };

  # Self-hosted macOS GitHub Actions runners for one repository
  # (modules/darwin/github-runners.nix): `count` single-job slots with the
  # labels self-hosted, macOS and ARM64, kept filled by a supervisor that uses
  # the owner's `gh` login. Omit to run none.
  githubRunners = {
    repository = "example-owner/example-repository";
    count = 4;
    # Optional extra labels by slot number. A job whose `runs-on` names one
    # waits in GitHub's queue until one of those slots is free; give the other
    # slots their own label so ordinary jobs never hold these.
    # slotLabels = {
    #   "1" = [ "example-heavy" ];
    #   "2" = [ "example-heavy" ];
    #   "3" = [ "example-general" ];
    #   "4" = [ "example-general" ];
    # };
  };

  # Releases asked for over a Unix socket by a job on those runners
  # (modules/darwin/release-socket.nix). launchd starts the service only when
  # a job connects to /var/lib/release-sockets/<name>/release.sock. The service
  # fetches the branch into refs/release-socket/<worktree name>/<branch>, checks that
  # the SHA is on that branch, moves its own worktree to the SHA and runs
  # `command` with the SHA appended. Needs githubRunners. Omit to run none.
  # Each service logs to ~/Library/Logs/release-socket-<name>.log.
  releaseSockets = {
    example-release = {
      repository = "/Users/replace-me/Developer/example-repository";
      worktree = "/Users/replace-me/Developer/example-repository-release";
      branch = "main";
      command = [
        "/bin/bash"
        "scripts/release.sh"
      ];
    };
  };

  # Each entry creates an isolated OrbStack Ubuntu machine with rootful Docker
  # (modules/home/ci-runner-vm.nix). `labels` go in the workflows' `runs-on`.
  # Omit `cpus` or `memory` to share the corresponding OrbStack global limit.
  # Omit ciRunnerVms to declare no Linux CI machines.
  # ciRunnerVms.example-runner = {
  #   repository = "example-owner/example-linux-repository";
  #   labels = [ "example-label" ];
  #   cpus = 8;
  #   memory = "16GiB";
  # };

  # SMB shares mounted at login by modules/home/network-shares.nix. Leave
  # `mounts` empty to disable the module entirely.
  #
  # The PASSWORD IS NOT HERE and must never be. This file names only the
  # server, the account and where the password is stored.
  networkShares = {
    server = "fileserver.example.invalid";
    account = "replace-me";
    mounts = [ ];
    # op:// reference, read through Connect for each mount. A reference, never a
    # password: any literal value in a Nix option is copied into the
    # world-readable store. Null uses the password saved in the login Keychain.
    passwordReference = null;
  };
}
