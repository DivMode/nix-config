# The two models that ./fluidvoice.nix chooses, so that FluidVoice works at its
# first start on a new Mac. The app itself fetches the speech model only during
# the first dictation, and the cleanup model only after a click on Download
# (ASRService.swift and PrivateAISettingsController.swift, 1.6.15).
#
# They come from the same public server and end up in the same places, byte for
# byte, as after that click (compared with the Studio's, 2026-12-23). A model that
# is there already belongs to the app, which also updates it. Their licence allows
# use in FluidVoice only and no copies elsewhere, so they stay out of the Nix store
# and its cache.
{ pkgs, ... }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };

  # What the app notes once a downloaded model has answered. Without it, Ripple
  # stays unused until somebody clicks.
  checked = "private-ai-provider|fluid-1.1-ripple|backend:mlx";
  marks = {
    VerifiedProviderFingerprints = builtins.toJSON { fluid-1 = checked; };
    VerifiedPrivateAIModelFingerprints = builtins.toJSON { "fluid-1.1-ripple" = checked; };
  };

  fetchModels = shell.writeShellApplication {
    name = "fetch-fluidvoice-models";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.jq
    ];
    text = ''
      cd "$HOME/Library/Application Support"
      speech=FluidAudio/Models/fluid-parakeet-pro-coreml
      cleanup=FluidIntelligence/Models
      record=$cleanup/.fluid-model-releases/fluid-1.1-ripple.json
      if [[ -e $speech && -e $record ]]; then exit 0; fi

      work=$(mktemp -d "$PWD/.fluidvoice-models.XXXXXX")
      trap 'rm -rf "$work"' EXIT
      # fetch PATH SHA256 FILE
      fetch() {
        /usr/bin/curl --fail --silent --show-error --proto '=https' --retry 8 --retry-all-errors \
          --create-dirs --output "$3" "https://models.fluidvoice.com/$1"
        [[ -z $2 ]] || sha256sum --check --quiet <<< "$2  $3"
      }

      # Fluid Speech Pro: ParakeetSpeechModelCatalog.swift names the archive, and
      # ParakeetArchiveDownloader.swift writes its hash beside the files.
      if [[ ! -e $speech ]]; then
        sum=f7af24d8352757b088dd18d150dfbbd2adf37f1d5013ebb036674f507a794333
        fetch parakeet/fluid-pro/1.0.0/fluid-parakeet-pro-coreml.tar $sum "$work/speech.tar"
        /usr/bin/tar -xf "$work/speech.tar" -C "$work"
        printf %s $sum > "$work/''${speech##*/}/.fluidvoice-archive-sha256"
        mkdir -p "''${speech%/*}"
        mv -T "$work/''${speech##*/}" "$speech"
      fi

      # Ripple: its release names the files and their hashes. The app keeps a copy of
      # that release and looks there for what is installed, so it comes last.
      if [[ ! -e $record ]]; then
        release=fluid-1.1/ripple/v2
        fetch $release/fluid-model-release.json "" "$work/release"
        jq -e '.modelID == "fluid-1.1-ripple" and (.revision | test("^[0-9a-f]{40}$"))
          and (.version | test("^[0-9.]+$"))
          and all(.files[].filename; test("^([A-Za-z0-9_-][A-Za-z0-9._-]*/)*[A-Za-z0-9_-][A-Za-z0-9._-]*$"))' \
          "$work/release" > /dev/null
        revision=$(jq -r .revision "$work/release")
        name=$(jq -r '"\(.modelID)-\(.version)-\(.revision[:12])"' "$work/release")
        # The app is at it, or was.
        if [[ -e $cleanup/$name ]]; then exit 0; fi
        jq -r '.files[] | "\(.sha256) \(.filename)"' "$work/release" > "$work/files"
        while read -r sum file; do
          fetch "$release/$revision/$file" "$sum" "$work/$name/$file"
        done < "$work/files"
        jq -c --arg name "$name" '{directoryName: $name, manifest: .}' "$work/release" > "$work/record"
        mkdir -p "''${record%/*}"
        mv -T "$work/$name" "$cleanup/$name"
        mv -T "$work/record" "$record"
        ${pkgs.lib.concatStrings (
          pkgs.lib.mapAttrsToList (key: json: ''
            /usr/bin/defaults read com.FluidApp.app ${key} > /dev/null 2>&1 ||
              /usr/bin/defaults write com.FluidApp.app ${key} -data "$(printf %s '${json}' | od -An -v -tx1 | tr -d ' \n')"
          '') marks
        )}
      fi
    '';
  };
in
{
  # Starts with the first activation on a new Mac, so the models arrive while the
  # rest is set up. Later logins find them and end at once.
  launchd.agents.fluidvoice-models = {
    enable = true;
    config = {
      ProgramArguments = [ "${fetchModels}/bin/fetch-fluidvoice-models" ];
      RunAtLoad = true;
    };
  };
}
