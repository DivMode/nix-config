# Where a Mac downloads finished programs, besides cache.nixos.org. A program
# that none of them has is built on the Mac.
rec {
  # This repository's own, for ./programs.nix. ../.github/workflows/nix-cache.yml
  # fills it, signs what is in it, and checks it against this key.
  own = {
    url = "https://divmode.github.io/nix-config";
    key = "nix-config-1:pHYE/TYcJGmyhnP0R+Ay5Qo/paZ3XHqLGS5LL6BPN9A=";
  };
  extra-substituters = [
    # numtide's (../modules/darwin/nix.nix says what it is for).
    (import ../bootstrap/metadata.nix).nixCache.url
    own.url
  ];
  extra-trusted-public-keys = [
    (import ../bootstrap/metadata.nix).nixCache.key
    own.key
  ];
  # Without this, a cache that a Mac has used before and cannot reach now stops
  # the build (tried 2026-12-24 with Nix 2.35.6), and so does a download that
  # breaks off.
  fallback = true;
  # The same as lines of nix.conf, for a Nix that has no nix.conf yet.
  conf = ''
    fallback = ${builtins.toJSON fallback}
    extra-substituters = ${toString extra-substituters}
    extra-trusted-public-keys = ${toString extra-trusted-public-keys}
  '';
}
