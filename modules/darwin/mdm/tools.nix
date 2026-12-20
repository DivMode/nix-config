{
  buildGoModule,
  fetchFromGitHub,
  fetchurl,
}:
let
  tool =
    pname: version: rev: hash: vendorHash:
    buildGoModule {
      inherit pname version vendorHash;
      src = fetchFromGitHub {
        owner = "micromdm";
        repo = pname;
        inherit rev hash;
      };
      subPackages = [ "cmd/${pname}" ];
      ldflags = [ "-X main.version=v${version}" ];
      meta.mainProgram = pname;
    };
in
{
  nanomdm =
    tool "nanomdm" "0.9.0" "54b9eaf13b03e5f5b64965469964717347660fa5"
      "sha256-XngjhSX8GW9Qx4ggsQVLREfDyA2D2rIUqiPI8NqUfj0="
      "sha256-W49woVx8MjNZsfGHPudYReTRggnjfZ4f3VKCwgqaaV0=";
  mdmutil =
    tool "mdmutil" "0.3.1" "c5d61f9cfa3f10aa3d174377a4f73e0a7a048e5f"
      "sha256-YwzyR0OUwm7Rgb1eGDMw8PrVVivfKe9cySpYWv5j1ak="
      "sha256-opNE4XrueKIJFpxxP4tNM8eaWYaSy5qw+9wRvpJvsRQ=";
  intermediate = fetchurl {
    url = "https://www.apple.com/certificateauthority/AppleWWDRCAG3.cer";
    hash = "sha256-3PIYeMd/QZjktGFPA9aW2JxmxmAI1CROG5kWGqyRYB8=";
  };
  root = fetchurl {
    url = "https://www.apple.com/appleca/AppleIncRootCertificate.cer";
    hash = "sha256-sLFzDsvH/0UFFCxJ8Slebtpryu1+LGjFvpG1oRAB8CQ=";
  };
}
