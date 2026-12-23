# Exercise the generated plan without credentials or an Apple API connection.
variables {
  profile = "travel.mobileconfig"
}

mock_provider "axm" {
  mock_data "axm_device_management_services" {
    defaults = {
      servers = [{
        id                = "builtin"
        server_type       = "APPLE_MDM"
        type              = "mdmServers"
        server_name       = "built in"
        created_date_time = ""
        updated_date_time = ""
      }]
    }
  }
  mock_data "axm_device_management_service" {
    defaults = { default_product_families = ["MAC"] }
  }
  mock_data "axm_configurations" {
    defaults = { configurations = [] }
  }
  mock_data "axm_blueprints" {
    defaults = { blueprints = [@travel@] }
  }
  mock_data "axm_blueprint" {
    defaults = { name = "nix-config travel-mac", device_ids = ["first", "second"], user_ids = [], user_group_ids = [] }
  }
  mock_data "axm_apps" {
    defaults = {
      apps = [{
        id            = "licensed", name = "Xcode", type = "apps", app_store_url = "", bundle_id = "",
        is_custom_app = false, supported_os = ["MAC_OS"], version = "", website_url = ""
      }]
    }
  }
  mock_data "axm_packages" {
    defaults = { packages = @valid@ }
  }
}

run "before_first_list" {
  command = plan
  override_data {
    target = data.axm_packages.all
    values = { packages = [for p in @valid@ : p if p.id != "id-warp"] }
  }
  override_data {
    target = data.axm_blueprints.all
    values = { blueprints = [@studio@] }
  }
  assert {
    condition = (
      length(axm_blueprint.mac) == 0 &&
      axm_configuration.privacy.configuration_profile == file(var.profile)
    )
    error_message = "Stage complete settings before the owner selects a Mac. Never create the travel list."
  }
}

run "duplicate_notifications" {
  command = plan
  variables {
    profile = "duplicate.mobileconfig"
  }
  expect_failures = [axm_configuration.privacy]
}

run "duplicate_blueprints" {
  command = plan
  override_data {
    target = data.axm_blueprints.all
    values = { blueprints = [@travel@, @duplicate@] }
  }
  expect_failures = [axm_configuration.privacy]
}

# Populate mock state in place of importing a list made in Apple Business.
run "existing_list" {
  command = apply
  variables {
    seed_members = ["first", "second"]
  }
  override_data {
    target = data.axm_blueprints.all
    values = { blueprints = [] }
  }
  assert {
    condition = (
      axm_blueprint.mac[0].device_ids == toset(["first", "second"]) &&
      axm_blueprint.mac[0].app_ids == toset(["licensed"]) &&
      axm_blueprint.mac[0].package_ids == toset(["id-installer", "id-warp"])
    )
    error_message = "The fixture needs both hand-added Macs, Xcode and a former package assignment."
  }
}

run "sync_contents" {
  command = plan
  assert {
    condition = (
      axm_blueprint.mac[0].device_ids == toset(["first", "second"]) &&
      axm_blueprint.mac[0].package_ids == toset(["id-installer"]) &&
      axm_blueprint.mac[0].app_ids == toset(["licensed"]) &&
      length(axm_blueprint.mac[0].user_ids) == 0 &&
      length(axm_blueprint.mac[0].user_group_ids) == 0 &&
      axm_blueprint.mac[0].configuration_ids == toset([axm_configuration.privacy.id])
    )
    error_message = "Preserve both Macs and sync only the bootstrap, Xcode and one configuration. Leave Cloudflare unassigned even when registered."
  }
}

run "hold" {
  command = plan
  variables {
    hold = true
  }
  assert {
    condition = (
      length(axm_blueprint.mac[0].package_ids) == 0 &&
      length(axm_blueprint.mac[0].app_ids) == 0 &&
      axm_blueprint.mac[0].device_ids == toset(["first", "second"]) &&
      axm_blueprint.mac[0].configuration_ids == toset([axm_configuration.privacy.id])
    )
    error_message = "A hold takes off only the installer and Xcode. Every Mac keeps its settings."
  }
}

run "empty_list_keeps_credentials" {
  command = plan
  override_data {
    target = data.axm_blueprints.all
    values = { blueprints = [@studio@, @travel@] }
  }
  override_data {
    target = data.axm_blueprint.members
    values = { name = "nix-config travel-mac", device_ids = [], user_ids = [], user_group_ids = [] }
  }
  assert {
    condition = (
      length(axm_blueprint.mac) == 1 &&
      axm_configuration.privacy.configuration_profile == file(var.profile)
    )
    error_message = "Removing the last Mac must leave the complete travel configuration available."
  }
}

run "direct_studio_overlap" {
  command = plan
  # The provider mock supplies the same device IDs for both detail lookups.
  override_data {
    target = data.axm_blueprints.all
    values = { blueprints = [@studio@, @travel@] }
  }
  expect_failures = [axm_configuration.privacy]
}

run "unexpected_user" {
  command = plan
  override_data {
    target = data.axm_blueprint.members
    values = { name = "nix-config travel-mac", user_ids = ["user"], user_group_ids = [] }
  }
  expect_failures = [axm_configuration.privacy]
}

run "unexpected_group" {
  command = plan
  override_data {
    target = data.axm_blueprint.members
    values = { name = "nix-config travel-mac", user_ids = [], user_group_ids = ["group"] }
  }
  expect_failures = [axm_configuration.privacy]
}

run "unregistered_package" {
  command = plan
  override_data {
    target = data.axm_packages.all
    values = { packages = [] }
  }
  expect_failures = [axm_configuration.privacy]
}

run "wrong_signed_hash" {
  command = plan
  override_data {
    target = data.axm_packages.all
    values = { packages = @stale@ }
  }
  expect_failures = [axm_configuration.privacy]
}

run "missing_xcode_license" {
  command = plan
  override_data {
    target = data.axm_apps.all
    values = { apps = [] }
  }
  expect_failures = [check.xcode_license]
  assert {
    condition     = length(axm_blueprint.mac[0].app_ids) == 0 && axm_blueprint.mac[0].device_ids == toset(["first", "second"])
    error_message = "Removing unlicensed Xcode must warn and preserve both hand-added devices."
  }
}

run "insufficient_app_licenses" {
  command = plan
  override_resource {
    target = axm_blueprint.mac
    values = { app_license_deficient = true }
  }
  expect_failures = [axm_blueprint.mac[0]]
}

run "privacy_attached_to_another_list" {
  command = plan
  override_data {
    target = data.axm_configurations.all
    values = {
      configurations = [{
        id                       = "privacy", name = "nix-config travel-mac", type = "", configuration_type = "CUSTOM_SETTING",
        configured_for_platforms = ["PLATFORM_MACOS"], created_date_time = "", updated_date_time = ""
      }]
    }
  }
  override_data {
    target = data.axm_blueprints.all
    values = { blueprints = [@studio@, @travel@] }
  }
  override_data {
    target = data.axm_blueprint.members
    values = { name = "nix-config mac-studio", device_ids = [], configuration_ids = ["privacy"] }
  }
  expect_failures = [axm_configuration.privacy]
}

run "duplicate_configurations" {
  command = plan
  override_data {
    target = data.axm_configurations.all
    values = {
      configurations = [for id in ["one", "two"] : {
        id                       = id
        name                     = "nix-config travel-mac"
        type                     = ""
        configuration_type       = "CUSTOM_SETTING"
        configured_for_platforms = ["PLATFORM_MACOS"]
        created_date_time        = ""
        updated_date_time        = ""
      }]
    }
  }
  expect_failures = [axm_configuration.privacy]
}

run "mac_default_elsewhere" {
  command = plan
  override_data {
    target = data.axm_device_management_service.builtin
    values = { default_product_families = [] }
  }
  expect_failures = [data.axm_device_management_service.builtin]
}
