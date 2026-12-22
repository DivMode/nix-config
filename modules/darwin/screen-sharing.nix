{
  config,
  lib,
  pkgs,
  ...
}:
{
  # Studio only. A missing access group allows everyone. Require the existing
  # group and check both short names and UUIDs before touching membership.
  system.activationScripts.postActivation.text = ''
    (
      set -euo pipefail
      owner=${lib.escapeShellArg config.system.primaryUser}
      group=com.apple.access_screensharing

      local_guid() {
        /usr/bin/dscl -plist . -read "$1" GeneratedUID |
          /usr/bin/plutil -extract dsAttrTypeStandard:GeneratedUID.0 raw -expect string -
      }
      owner_guid=$(local_guid "/Users/$owner")
      admin_guid=$(local_guid /Groups/admin)

      sharing_access() {
        /usr/bin/dscl -plist . -read "/Groups/$group" RecordName GroupMembership GroupMembers NestedGroups |
          /usr/bin/plutil -convert json -o - - |
          ${lib.getExe pkgs.jq} -er --arg group "$group" --arg owner "$owner" \
            --arg userID "$owner_guid" --arg adminID "$admin_guid" '
              (.["dsAttrTypeStandard:GroupMembership"] // []) as $names |
              (.["dsAttrTypeStandard:GroupMembers"] // []) as $users |
              (.["dsAttrTypeStandard:NestedGroups"] // []) as $groups |
              if .["dsAttrTypeStandard:RecordName"] != [$group] then
                error("Expected the local Screen Sharing access group")
              else
                (if $names == [] and $users == [] then "empty"
                 elif $names == [$owner] and $users == [$userID] then "owner"
                 else error("Unexpected Screen Sharing users") end)
                + (if $groups == [] then ""
                   elif $groups == [$adminID] then "+admin"
                   else error("Unexpected nested Screen Sharing groups") end)
              end'
      }

      access=$(sharing_access)
      if [[ $access == empty* ]]; then
        /usr/sbin/dseditgroup -o edit -n . -a "$owner" -t user "$group"
      fi
      if [[ $access == *+admin ]]; then
        /usr/sbin/dseditgroup -o edit -n . -d admin -t group "$group"
      fi
      access=$(sharing_access)
      if [[ $access != owner ]]; then
        echo >&2 "Screen Sharing requires exactly the primary local user"
        exit 1
      fi

      # enable persists across boots. Load the socket now only if needed,
      # accepting a concurrent bootstrap only if the service is now present.
      service=system/com.apple.screensharing
      /bin/launchctl enable "$service"
      if ! /bin/launchctl print "$service" >/dev/null 2>&1; then
        /bin/launchctl bootstrap system /System/Library/LaunchDaemons/com.apple.screensharing.plist ||
          /bin/launchctl print "$service" >/dev/null
      fi
    )
  '';
}
