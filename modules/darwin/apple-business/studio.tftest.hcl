variables {
  profile = "main.tf.json"
}

mock_provider "axm" {
  mock_data "axm_configurations" {
    defaults = { configurations = [] }
  }
  mock_data "axm_blueprints" {
    defaults = { blueprints = [] }
  }
  mock_data "axm_users" {
    defaults = { users = [{ id = "owner", status = "ACTIVE", managed_apple_account = "account", is_external_user = false, role_ou_list = [{ role_name = "Administrator", ou_id = "" }], cost_center = "", created_date_time = "", department = "", division = "", email = "", employee_number = "", first_name = "", job_title = "", last_name = "", middle_name = "", phone_numbers = [], start_date_time = "", type = "users", updated_date_time = "" }] }
  }
}

run "studio_user_only" {
  command = plan
  assert {
    condition = (
      axm_blueprint.mac[0].user_ids == toset(["owner"]) &&
      length(axm_blueprint.mac[0].device_ids) == 0 && length(axm_blueprint.mac[0].user_group_ids) == 0 &&
      length(axm_blueprint.mac[0].app_ids) == 0 && length(axm_blueprint.mac[0].package_ids) == 0
    )
    error_message = "Only the active administrator gets Studio privacy settings, without travel software."
  }
}

run "missing_administrator" {
  command = plan
  override_data {
    target = data.axm_users.all
    values = { users = [] }
  }
  expect_failures = [axm_configuration.privacy]
}
