{
  config,
  lib,
  pkgs,
  ...
}:
{
  # Home Manager checks the file after a change. Ghostty 1.3.1 empties a regular
  # file it writes its output to, even one opened for appending: on 2026-12-22
  # UTC this step cut the travel Mac's setup log from 226,734,077 to 622 bytes.
  # A pipe keeps the log, the message and, with activation's pipefail, the status.
  xdg.configFile."ghostty/config".onChange =
    lib.mkForce "${lib.getExe config.programs.ghostty.package} +validate-config --config-file=${config.xdg.configHome}/ghostty/config 2>&1 | cat";

  # Ghostty is the terminal; Herdr provides the persistent workspace and pane
  # management, so a plain terminal emulator is enough.
  programs.ghostty = {
    enable = true;

    # `pkgs.ghostty` is Linux-only: nixpkgs cannot build Ghostty from source on
    # Darwin, so the module's default package fails to evaluate here.
    # `ghostty-bin` is the vendor's signed macOS build.
    #
    # Held at the installed version. A newer one replaces the copied app, which
    # macOS refused to a T3 Code session on 2026-12-22 (opening its Info.plist
    # for writing: "operation not permitted"), and Home Manager copies apps
    # before it loads launch agents, so a rebuild would stop halfway. To
    # update, first allow T3 Code under Privacy & Security > App Management,
    # then use plain `pkgs.ghostty-bin`.
    package = pkgs.ghostty-bin.overrideAttrs (_: {
      version = "1.3.1";
      src = pkgs.fetchurl {
        url = "https://release.files.ghostty.org/1.3.1/Ghostty.dmg";
        hash = "sha256-GM/ysKbO6Q7q2cfTBk6AiiUqQLryFKp1LB7LeTuPX2k=";
      };
    });

    enableZshIntegration = true;

    # bat is not declared on this machine, so there is no syntax cache to add a
    # Ghostty grammar to. Re-enable alongside a `programs.bat` declaration.
    installBatSyntax = false;

    settings = {
      # nix-darwin installs this family system-wide in modules/darwin/fonts.nix.
      # The `Mono` variant is the one whose Nerd Font glyphs stay inside a
      # single cell, which is what Starship's nerd-font-symbols preset needs.
      font-family = "JetBrainsMono Nerd Font Mono";
      font-size = 14;

      # Names are the display form printed by `ghostty +list-themes`, spaces and
      # capitals included; `catppuccin-mocha` is rejected as not found. The
      # `light:,dark:` pair follows the macOS appearance setting.
      theme = "light:Catppuccin Latte,dark:Catppuccin Mocha";

      # Nix owns the version through flake.lock; Sparkle cannot write to the
      # store path anyway.
      auto-update = "off";

      # Herdr owns session persistence. Restoring macOS window state on top of
      # that reopens panes that Herdr is also restoring.
      window-save-state = "never";

      # Ghostty 1.3.1 defaults three of its own prompts to on, verified with
      # `ghostty +show-config --default`: `clipboard-read = ask`,
      # `clipboard-paste-protection = true`, `macos-shortcuts = ask`. The first
      # fires every time a program in the terminal reads the clipboard through
      # OSC 52, which is constant under an agent CLI, so it is the one that
      # nags. These are Ghostty's own settings, not macOS TCC grants, which this
      # repository never automates.
      clipboard-read = "allow";
      clipboard-paste-protection = false;

      # Lets Shortcuts drive Ghostty without the one-time macOS-style consent
      # dialog. Ghostty's own docs call this "a powerful feature but ... a
      # security risk": any installed shortcut can then run commands here.
      # Revert to "ask" to take that back.
      macos-shortcuts = "allow";

      # NOT changed: `confirm-close-surface` stays true. It is the guard that
      # stops a pane with a live process being closed by accident, which is a
      # different thing from a permission prompt.
    };
  };

  # macOS has no single "default terminal" setting and nix-darwin exposes no
  # option for one. The closest mechanism is the LaunchServices document-type
  # handler, which decides what opens an executable script. `duti -x` and
  # `duti -d` read that table back; ./default-handlers.nix writes it.
  home.packages = [ pkgs.duti ];

  # The locale every shell starts with. Herdr panes used to inherit LANG from
  # the Ghostty that started the Herdr server; since ./herdr/server-app.nix
  # moved the server under launchd, the server's environment has none, and on
  # 2026-10-06 a pane showed LANG empty. Declared here, each shell sets it
  # itself, whatever started it. en_US is this Mac's AppleLocale.
  home.sessionVariables.LANG = "en_US.UTF-8";

  # Roles mirror what Ghostty.app's own Info.plist declares, because
  # LaunchServices ignores a claim an application does not support:
  #
  #   * `public.unix-executable` — declared with CFBundleTypeRole = Shell.
  #   * `com.apple.terminal.shell-script` — declared by extension (.command,
  #     .sh, .zsh, .csh, .tool, .pl) with CFBundleTypeRole = Editor.
  #
  # Ghostty also declares `public.directory` at LSHandlerRank = Alternate. That
  # is deliberately NOT claimed: it would make double-clicked folders open a
  # terminal instead of Finder.
  # Applied by ./default-handlers.nix, which explains why not with `duti -s`.
  nixConfig.defaultHandlers = {
    "public.unix-executable" = {
      bundleId = "com.mitchellh.ghostty";
      role = "shell";
    };
    "com.apple.terminal.shell-script" = {
      bundleId = "com.mitchellh.ghostty";
      role = "editor";
    };
  };

  programs.starship = {
    enable = true;
    enableZshIntegration = true;
    presets = [ "nerd-font-symbols" ];
    settings.add_newline = false;
  };
}
