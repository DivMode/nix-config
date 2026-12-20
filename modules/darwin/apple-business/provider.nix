{
  buildGo127Module,
  terraform-providers,
}:
# mkProvider installs the buildGoModule output in the local mirror layout
# expected by opentofu.withPlugins. go.mod requires Go 1.27.3 or later.
terraform-providers.mkProvider rec {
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
}
