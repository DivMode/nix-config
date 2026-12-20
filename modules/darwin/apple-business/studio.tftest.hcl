# No ADE assignment, travel credentials, packages or Apps and Books license.
variables {
  serial      = "STUDIO"
  peer_serial = "MINI"
  profile     = "main.tf.json"
}

mock_provider "axm" {
  mock_data "axm_configurations" {
    defaults = { configurations = [] }
  }
  mock_data "axm_blueprints" {
    defaults = {
      blueprints = [{
        id = "travel", name = "nix-config travel-mac", type = "", status = "",
        description = "", app_license_deficient = false, created_date_time = "", updated_date_time = ""
      }]
    }
  }
  mock_data "axm_blueprint" {
    defaults = { device_ids = ["MINI"] }
  }
  mock_data "axm_organization_device" {
    defaults = { serial_number = "STUDIO", released_from_org_date_time = null }
  }
}

run "studio_device" {
  command = plan
  assert {
    condition = (
      axm_blueprint.mac[0].device_ids == toset(["STUDIO"]) &&
      length(axm_blueprint.mac[0].user_ids) == 0 && length(axm_blueprint.mac[0].user_group_ids) == 0 &&
      length(axm_blueprint.mac[0].app_ids) == 0 && length(axm_blueprint.mac[0].package_ids) == 0
    )
    error_message = "The Studio must target only its own device, with no travel software."
  }
}

run "studio_before_enrollment" {
  command = plan
  variables { serial = "" }
  assert {
    condition     = length(axm_blueprint.mac) == 0 && length(data.axm_organization_device.mac) == 0 && length(data.axm_blueprint.peer) == 0
    error_message = "Apple Business rejects a blueprint without members, so an unset serial must create none and skip device and peer lookups."
  }
}

run "same_declared_serial" {
  command = plan
  variables { peer_serial = "STUDIO" }
  expect_failures = [axm_blueprint.mac]
}

run "studio_already_in_travel_blueprint" {
  command = plan
  override_data {
    target = data.axm_blueprint.peer
    values = { device_ids = ["STUDIO"] }
  }
  expect_failures = [axm_blueprint.mac]
}

# The Studio was previously assigned as the mini. Travel sync has not yet
# applied the replacement serial, so the old device is still a recipient.
run "travel_serial_changed_before_travel_sync" {
  command = plan
  variables {
    serial      = "MINI"
    peer_serial = "REPLACEMENT"
  }
  override_data {
    target = data.axm_organization_device.mac
    values = { serial_number = "MINI", released_from_org_date_time = null }
  }
  expect_failures = [axm_blueprint.mac]
}
