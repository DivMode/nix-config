rec {
  identifier = "org.nix-config.bootstrap";
  version = "1.1.1";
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
  dialog = rec {
    version = "3.1.1";
    build = "5000";
    name = "swiftDialog ${version}";
    url = "https://github.com/swiftDialog/swiftDialog/releases/download/v${version}/dialog-${version}-${build}.pkg";
    hash = "58a77a5e963099c04e545c27f5b3abd8c2dbfdb6394101f31477a78242726c93";
    # Apple registers the application. The package receipt is au.csiro.dialogcli.
    identifier = "au.csiro.dialog";
    teamIdentifier = "PWA5E9TQ59";
  };
  xcodeId = "497799835";
}
