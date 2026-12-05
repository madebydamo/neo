occ() { docker exec --user www-data nextcloud php occ "$@"; }

echo "Running Nextcloud setup..."
# Not a pipe into grep -q: under pipefail its early exit fails the status call.
status=$(occ status 2>/dev/null || true)
if grep -Eq 'needsDbUpgrade:[[:space:]]*true' <<<"$status"; then
  echo "Pending Nextcloud DB upgrade detected, running occ upgrade..."
  occ upgrade
  occ maintenance:mode --off || true
fi

occ config:system:set maintenance_window_start --value "$NEO_MAINTENANCE_WINDOW_START" --type integer
occ config:system:set default_phone_region --value "$NEO_PHONE_REGION"
occ config:system:set instanceid --value "$NEO_INSTANCE_ID"
occ config:system:set overwritehost --value "$NEO_HOST"
occ config:system:set trusted_proxies 0 --value '0.0.0.0/0' --type string
occ maintenance:repair --include-expensive
occ db:add-missing-indices
echo "Nextcloud setup completed."
