# Bash's redir.c (here_document_to_fd) fills its own pipe before reading it.
# In XNU's bsd/kern/sys_pipe.c (pipesize_blocks, choose_pipespace, pipe_write),
# a pipe starts at 512 bytes and cannot grow past the global pipe memory cap
# (PIPE_KVAMAX in bsd/sys/pipe.h). A ~700-byte codex-journal here-string hung
# on 2026-12-03. Cap in-pipe writes at 512 bytes and use files above that.
{ pkgs }:
let
  limitHeredocPipe =
    package:
    package.overrideAttrs (old: {
      env = old.env // {
        NIX_CFLAGS_COMPILE = old.env.NIX_CFLAGS_COMPILE + " -DHEREDOC_PIPESIZE=512";
      };
    });

  bash = limitHeredocPipe pkgs.bashNonInteractive;
  bashInteractive = limitHeredocPipe pkgs.bashInteractive;

  builders = import (pkgs.path + "/pkgs/build-support/trivial-builders") {
    inherit (pkgs)
      lib
      config
      stdenv
      stdenvNoCC
      ;
    inherit (pkgs.pkgsBuildHost) jq shellcheck-minimal lndir;
    runtimeShell = "${bash}${bash.shellPath}";
  };
in
{
  inherit bash bashInteractive;
  inherit (builders) writeShellApplication writeShellScript writeShellScriptBin;
}
