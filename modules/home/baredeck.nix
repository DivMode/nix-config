# BareDeck drives the Stream Deck MK.2 from T3 Code (DivMode/baredeck). This
# Mac runs it the way any user does: Homebrew installs it from the DivMode tap
# (modules/darwin/homebrew.nix), and the app does the rest from its deck file.
# It issues its own T3 Code token with T3 Code's CLI, writes it to
# `token_file`, and installs or removes its own login item to match
# `start_at_login` (BareDeck 0.5). With no `origin` it finds T3 Code from
# T3 Code's own runtime file (BareDeck 0.6). Nothing here builds it, starts it
# or connects it to T3 Code, so the owner uses the same paths as every other
# user.
#
# The deck is the commented baredeck.toml beside this module, in this checkout.
# ~/.config/baredeck/deck.toml links to it, so editing it in BareDeck's window
# or as text changes this repository, and the running deck shows every save at
# once. A save is an ordinary change here: commit it like any other.
{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  delivery = pkgs.rustPlatform.buildRustPackage {
    pname = "baredeck-delivery";
    version = "0.1.0";
    src = ./baredeck-delivery;
    cargoLock.lockFile = ./baredeck-delivery/Cargo.lock;
    nativeCheckInputs = [ pkgs.git ];
    meta.mainProgram = "baredeck-delivery";
  };

  checkoutDeck =
    assert lib.assertMsg (
      local.projects ? nixconfig
    ) "baredeck: local.nix must set projects.nixconfig, the checkout the deck file links to";
    "${local.projects.nixconfig}/modules/home/baredeck.toml";

  # The op:// reference of the UniFi Network Integration API key, from the
  # ignored local.nix.
  unifiKeyReference = local.onePassword.unifiApiKeyReference or null;
  # The deck's `api_key_file` for the UniFi plugin (baredeck.toml).
  unifiKeyFile = "${config.xdg.configHome}/baredeck/unifi-key";

  # The UniFi plugin reads its API key from a file, never from deck.toml
  # (DivMode/baredeck, README "UniFi plugin"). The key lives only in
  # 1Password, and activation never reads 1Password (./secrets.nix), so this
  # runs as an agent at login and whenever its plist changes, as oMLX's
  # settings writer does (./omlx.nix): it reads the key through Connect and
  # writes the file, mode 0600, only when the key differs, so the plugin never
  # meets a half-written file.
  writeUnifiKey = shell.writeShellApplication {
    name = "baredeck-unifi-key";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.diffutils
    ];
    text = ''
      file=${lib.escapeShellArg unifiKeyFile}
      key="$(${pkgs.python3}/bin/python3 ${../../scripts}/onepassword-connect-read.py \
        ${lib.escapeShellArg config.nixConfig.secrets.onePassword.connect.envPath} \
        ${lib.escapeShellArg (toString unifiKeyReference)})"
      if [[ -z "$key" || "$key" =~ [[:space:]] ]]; then
        echo "the UniFi API key read from 1Password is empty or holds whitespace" >&2
        exit 1
      fi

      mkdir -p "$(dirname "$file")"
      umask 077
      next="$(mktemp "$file.XXXXXX")"
      printf '%s' "$key" > "$next"
      if [[ -e "$file" ]] && cmp -s "$next" "$file"; then
        rm "$next"
      else
        mv "$next" "$file"
        echo "$(date -u +%FT%TZ) wrote $file"
      fi
    '';
  };
in
{
  # A link to baredeck.toml in the checkout rather than a store copy, so the
  # app can save it and the deck reloads it on its own. While another branch
  # is checked out there, the deck shows that branch's baredeck.toml.
  xdg.configFile."baredeck/deck.toml".source = config.lib.file.mkOutOfStoreSymlink checkoutDeck;

  # `baredeck-deliver --apply` reconciles one step of BareDeck delivery
  # (docs/operations/rebuild.md, "BareDeck delivery"); `--check` only reports.
  # Only the development Mac has the signing checkout. GitHub starts it: the
  # baredeck and homebrew-tap repositories send their workflow_run webhooks to
  # a T3 Code webhook automation, which runs this once per event and reports
  # the result, failure included, in its T3 thread. No timer polls GitHub.
  home.packages = lib.optional (local.projects ? baredeck) (
    pkgs.runCommand "baredeck-deliver" { nativeBuildInputs = [ pkgs.makeBinaryWrapper ]; } ''
      makeWrapper ${lib.getExe delivery} $out/bin/baredeck-deliver \
        --append-flags ${
          lib.escapeShellArg (
            lib.escapeShellArgs [
              local.projects.nixconfig
              local.projects.baredeck
            ]
          )
        } \
        --set PATH ${lib.escapeShellArg "/etc/profiles/per-user/${local.user}/bin:/run/current-system/sw/bin:/nix/var/nix/profiles/default/bin:/usr/bin:/bin:/usr/sbin:/sbin"} \
        --set CONNECT_SIGNER ${lib.escapeShellArg config.programs.git.settings.gpg.ssh.program} \
        --set CONNECT_TRANSPORT ${lib.escapeShellArg config.programs.git.settings.core.sshCommand} \
        --set GH_PROMPT_DISABLED 1 \
        --set GIT_TERMINAL_PROMPT 0
    ''
  );

  # A failed run (Connect unreachable, no network at login) retries after
  # the throttle interval; a successful one exits 0 and stays down.
  launchd.agents.baredeck-unifi-key = lib.mkIf (unifiKeyReference != null) {
    enable = true;
    config = {
      ProgramArguments = [ (lib.getExe writeUnifiKey) ];
      RunAtLoad = true;
      KeepAlive.SuccessfulExit = false;
      ThrottleInterval = 60;
      ProcessType = "Background";
      StandardOutPath = "${config.home.homeDirectory}/Library/Logs/baredeck-unifi-key.log";
      StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/baredeck-unifi-key.log";
    };
  };
}
