# T3 0.1.16 saves settings by rename (shared/src/atomicWrite.ts). Exchange
# instead of replacing so a save between the comparison and rename survives.
{ pkgs, transform }:
''
  before=$(/usr/bin/shasum -a 256 < "$file")
  next=$(/usr/bin/mktemp "$file.XXXXXX")
  trap '/bin/rm -f "$next"' EXIT
  ${pkgs.jq}/bin/jq ${pkgs.lib.trim transform} "$file" > "$next"
  if [[ ! -s "$next" ]]; then exit 0; fi
  desired=$(/usr/bin/shasum -a 256 < "$next")
  if [[ "$before" != "$(/usr/bin/shasum -a 256 < "$file")" ]]; then
    echo "T3 settings changed during activation" >&2
    exit 1
  fi
  # After this point the temporary path may hold another writer's data.
  trap - EXIT
  ${pkgs.coreutils}/bin/mv --exchange --no-copy "$next" "$file"
  if [[ "$before" != "$(/usr/bin/shasum -a 256 < "$next")" ]]; then
    if [[ "$desired" == "$(/usr/bin/shasum -a 256 < "$file")" ]]; then
      ${pkgs.coreutils}/bin/mv --exchange --no-copy "$next" "$file"
    fi
    echo "Concurrent T3 save. Preserved both versions at $file and $next" >&2
    exit 1
  fi
  /bin/rm -f "$next"
  if [[ "$desired" != "$(/usr/bin/shasum -a 256 < "$file")" ]]; then
    echo "T3 replaced the migrated settings" >&2
    exit 1
  fi
''
