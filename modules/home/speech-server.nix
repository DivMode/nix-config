# A speech server for one of the owner's phone apps: Cohere Transcribe 2 (open
# weights, Apache 2.0) on this Mac's GPU, with word times, behind the API of
# OpenAI for transcription. Of the open models tried on 2026-12-30 it was the
# best for Korean mixed with English. oMLX (./omlx.nix) can't run it: 0.7.2
# carries mlx-audio 0.5.7, and this model came with 0.6.
#
# The app's cloud worker reaches it through a Cloudflare Tunnel that has no
# public hostname. The server itself has no login, so it listens on loopback only.
#
# Everything is on the internal disk. A launchd job that opens files on an
# external volume makes macOS ask for access.
{
  config,
  lib,
  local,
  pkgs,
  ...
}:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };
  home = config.home.homeDirectory;
  state = "${home}/Library/Application Support/nix-config/speech-server";

  # The app's infrastructure code names the same port and model folder.
  port = 18790;
  model = "cohere-transcribe-2";

  # The op:// reference of the tunnel's connector token, from the ignored local.nix.
  tunnelToken = local.onePassword.speechTunnelTokenReference or null;

  serve = shell.writeShellApplication {
    name = "speech-server";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.curl
      pkgs.findutils
      pkgs.uv
    ];
    text = ''
      # The server writes each request's audio to /tmp and deletes it afterwards.
      # Only this user may read it, and what a crash left behind goes now.
      umask 077
      find /private/tmp -maxdepth 1 -type f -user "$UID" -regextype posix-extended \
        -regex '/private/tmp/[0-9]+\.[0-9]+_[0-9a-f]{32}\.wav' -delete

      state=${lib.escapeShellArg state}
      mkdir -p "$state/models"
      cd "$state/models"
      export UV_CACHE_DIR="$state/uv" UV_PYTHON_INSTALL_DIR="$state/python" UV_TOOL_DIR="$state/tools"
      export HF_HOME="$state/huggingface" HF_HUB_DISABLE_TELEMETRY=1
      # The date pins what the package itself leaves open.
      export UV_EXCLUDE_NEWER=2026-12-30T00:00:00Z
      run=(uv tool run --managed-python --python 3.12 --from 'mlx-audio[stt,server]==0.6.13')

      # The published weights, once, in the precision this server uses.
      if [[ ! -e ${model} ]]; then
        rm -rf ${model}.new
        "''${run[@]}" mlx_audio.convert --hf-path CohereLabs/cohere-transcribe-2.0 \
          --mlx-path ${model}.new --dtype bfloat16
        mv ${model}.new ${model}
        rm -rf "$HF_HOME"
      fi

      # A request names its model, and an unknown name would be downloaded and
      # loaded. Offline, only a folder on this Mac can be. No web page may read
      # an answer.
      export HF_HUB_OFFLINE=1 MLX_AUDIO_ALLOWED_ORIGINS=http://127.0.0.1:${toString port}

      # The first answer takes 13 seconds: the model loads and prepares the GPU.
      # This asks for it now, so that no call waits for it. It goes on asking,
      # because macOS compresses the memory of an idle model while builds need
      # room: after 3 quiet minutes an answer took 2.7 seconds, and the app waits
      # 1.5. A server that can't answer may also not stop when asked, so its
      # process group is killed, and launchd starts it again. "0" is that group.
      # Its number is not $$, because the launcher leads it.
      /usr/bin/say --output-file "$state/warm-up.wav" --data-format LEI16@8000 "Hello, this is a test."
      ask() {
        curl --fail --silent --show-error --output /dev/null \
          --max-time 60 --retry 60 --retry-delay 2 --retry-max-time 180 --retry-all-errors \
          --form "file=@$state/warm-up.wav" --form model=${model} --form language=ko \
          --form word_timestamps=true --form response_format=verbose_json \
          "http://127.0.0.1:${toString port}/v1/audio/transcriptions"
      }
      { while ask; do sleep 10; done; kill -KILL 0; } &

      # Started this way it takes no WebSockets, which any web page could open.
      # Its standard output can hold transcripts.
      exec "''${run[@]}" uvicorn mlx_audio.server:app --host 127.0.0.1 --port ${toString port} \
        --loop asyncio --ws none >/dev/null
    '';
  };

  connect = shell.writeShellApplication {
    name = "speech-tunnel";
    text = ''
      # cloudflared takes the token from its environment, so it is in no
      # argument list and no file.
      TUNNEL_TOKEN="$(${pkgs.python3}/bin/python3 ${../../scripts}/onepassword-connect-read.py \
        ${lib.escapeShellArg config.nixConfig.secrets.onePassword.connect.envPath} \
        ${lib.escapeShellArg (toString tunnelToken)})"
      export TUNNEL_TOKEN
      exec ${lib.getExe pkgs.cloudflared} tunnel --no-autoupdate run
    '';
  };

  agent = program: {
    enable = true;
    config = {
      ProgramArguments = [ (lib.getExe program) ];
      RunAtLoad = true;
      KeepAlive = true;
      ThrottleInterval = 30;
      # A call waits for these. "Background" would slow them down.
      ProcessType = "Interactive";
      StandardOutPath = "${home}/Library/Logs/${program.name}.log";
      StandardErrorPath = "${home}/Library/Logs/${program.name}.log";
    };
  };
in
{
  assertions = [
    {
      assertion = tunnelToken == null || builtins.match "op://[^/]+/[^/]+/[^/?]+" tunnelToken != null;
      message = "local.onePassword.speechTunnelTokenReference must be an op://vault/item/field URI, never the token itself. A literal value here would be copied into the world-readable Nix store.";
    }
  ];

  launchd.agents = lib.mkIf (tunnelToken != null) {
    speech-server = agent serve;
    speech-tunnel = agent connect;
  };
}
