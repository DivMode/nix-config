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
  # v0.9.0 and upstream main corrupt the kv queue: removing the tail leaves
  # the new last item pointing at it (after a NotNow an acknowledged command
  # is served again and later ones become unreachable); a repeated report,
  # or a late one after a clear, rewrites the queue's ends; and an enqueue
  # racing a report can lose its head (upstream issue 312), as can a
  # command linked before its bytes were stored. Each test in the patch
  # fails without its fix (reproduced 2026-12-19).
  nanomdm =
    (tool "nanomdm" "0.9.0" "54b9eaf13b03e5f5b64965469964717347660fa5"
      "sha256-XngjhSX8GW9Qx4ggsQVLREfDyA2D2rIUqiPI8NqUfj0="
      "sha256-W49woVx8MjNZsfGHPudYReTRggnjfZ4f3VKCwgqaaV0="
    ).overrideAttrs
      {
        patches = [ ./nanomdm-queue.patch ];
        checkPhase = ''
          runHook preCheck
          go test ./storage/inmem ./storage/diskv
          runHook postCheck
        '';
      };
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
