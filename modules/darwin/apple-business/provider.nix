{
  buildGo127Module,
  terraform-providers,
}:
# mkProvider installs the buildGoModule output in the local mirror layout
# expected by opentofu.withPlugins. go.mod requires Go 1.27.3 or later.
(terraform-providers.mkProvider rec {
  owner = "neilmartin83";
  repo = "terraform-provider-axm";
  rev = "v1.16.0";
  spdx = "MPL-2.0";
  mkProviderGoModule = buildGo127Module;
  hash = "sha256-ZU52LN6UYqmD3vtxTWl5etQa62nH/AAUfSE1SFub8mM=";
  vendorHash = "sha256-3OxH2OB5iLRGhnLVFhO6egJC+9O9XzHmfKD3HK1skyg=";
  # Final release (docs/index.md). Once published, change the source and
  # run tofu state replace-provider neilmartin83/axm macadmins/axm.
  provider-source-address = "registry.opentofu.org/${owner}/axm";
}).overrideAttrs
  {
    # Keep oauth2.ReuseTokenSource and the in-memory assertion, but remove
    # all four disk-cache calls. No EXIT trap can run after a power loss.
    postPatch = ''
      # v1.16.0 decodes enrolled_user_id but omits it from the field
      # allowlist. Request it to check user scope against the mini's enrollment.
      # https://developer.apple.com/documentation/applebusinessapi/get-apple-mdm-enrolled-devices
      substituteInPlace internal/resources/apple_device_management_devices/data_source.go \
        --replace-fail '"installedAppCount",' '"installedAppCount", "enrolledUserId",'
      substituteInPlace internal/client/client.go \
        --replace-fail 'initialToken := ts.loadCachedOAuthToken()' "" \
        --replace-fail 'oauth2.ReuseTokenSource(initialToken, ts)' 'oauth2.ReuseTokenSource(nil, ts)'
      substituteInPlace internal/client/client_oauth.go \
        --replace-fail '_ = ts.loadCachedAssertion()' "" \
        --replace-fail '_ = s.saveCachedAssertion()' "" \
        --replace-fail '_ = s.saveCachedToken(token)' ""
    '';
    # Upstream's HTTP fixtures use loopback. Its OAuth success test exchanges
    # a token and would leave an assertion and token in a stock v1.16.0 build.
    __darwinAllowLocalNetworking = true;
    doCheck = true;
    checkPhase = ''
      runHook preCheck
      go test ./...
      if [[ -e "$TMPDIR/.axm" ]]; then
        echo "axm wrote its OAuth disk cache" >&2
        exit 1
      fi
      runHook postCheck
    '';
  }
