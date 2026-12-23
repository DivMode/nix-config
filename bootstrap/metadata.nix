rec {
  identifier = "org.nix-config.bootstrap";
  version = "1.1.6";
  name = "nix-config bootstrap ${version}";
  directory = "/Library/Management/nix-config";
  # launchd starts this signed program, so the privacy profile can name it.
  launcher = "${directory}/nix-agent-launcher";
  # The signed asset is published outside this repository; its URL and
  # digest are appleBusiness.bootstrapUrl and bootstrapSha256 in local.nix.
  warp = rec {
    version = "2026.9.3927.0";
    name = "Cloudflare One ${version}";
    url = "https://downloads.cloudflareclient.com/v1/download/macos/version/${version}";
    hash = "6e5a3b00be447d5cf64c44ca967fcc522638e07405f38d86814c39eb0056e02d";
    identifier = "com.cloudflare.1dot1dot1dot1.macos";
    teamIdentifier = "68WVV388M8";
  };
  xcodeId = "497799835";
  # numtide's binary cache (modules/darwin/nix.nix says what it is for).
  nixCache = {
    url = "https://cache.numtide.com";
    key = "niks3.numtide.com-1:DTx8wZduET09hRmMtKdQDxNNthLQETkc/yaX7M4qK0g=";
  };
}
