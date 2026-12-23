# Exercise the real provider schema without credentials or an Apple API connection.
mock_provider "axm" {
  mock_data "axm_apple_device_management_devices" {
    defaults = { devices = [{ id = "opaque", device_capacity = "", device_name = "", enrolled_user_id = "", installed_app_count = 1, model = "", product_family = "", serial_number = "", type = "" }] }
  }
  mock_data "axm_apple_device_management_device" {
    defaults = {
      serial_number           = "PRIVATESERIAL", device_name = "Private name", udid = "PRIVATEUDID"
      last_enrollment         = "2026-01-02T00:00:00Z"
      last_check_in_date_time = "2026-01-02T00:01:00Z"
      installed_apps = [{
        app_name = "Xcode", app_version = "1", bundle_id = "com.apple.dt.Xcode", install_state = "INSTALLED", update_available = false
      }]
    }
  }
  mock_data "axm_blueprints" {
    defaults = {
      blueprints = [{
        id                    = "travel", name = "nix-config travel-mac", type = "blueprints", status = "", description = "",
        app_license_deficient = false, created_date_time = "", updated_date_time = ""
      }]
    }
  }
  mock_data "axm_blueprint" {
    defaults = { name = "nix-config travel-mac", device_ids = ["PRIVATESERIAL"], package_ids = ["one"], app_ids = [], configuration_ids = ["one"] }
  }
}

run "records" {
  command = plan
  assert {
    condition = (
      output.macs[0].enrolled == "2026-01-02T00:00:00Z" &&
      output.macs[0].apps["com.apple.dt.Xcode"] == ["INSTALLED"] &&
      output.macs[0].lists == ["nix-config travel-mac"] &&
      output.lists[0].packages == 1
    )
    error_message = "Show when each Mac enrolled, what Apple sent it and which list it is on."
  }
  assert {
    condition     = !strcontains(jsonencode([output.macs, output.lists]), "PRIVATE") && !strcontains(jsonencode(output.macs), "Private name")
    error_message = "Keep serial numbers, device IDs and names out of the output."
  }
}
