# One attempt of collabora-setup (lib.neo.mkSetupService retries it).
occ() {
  docker exec --user www-data nextcloud php occ "$@"
}

echo "Configuring Collabora integration..."

# Wait until Nextcloud is out of maintenance / upgrade so occ app
# commands and richdocuments:* are available.
status_out="$(occ status 2>/dev/null)" || {
  echo "Nextcloud occ status not ready" >&2
  exit 1
}
if grep -Eq 'maintenance:[[:space:]]*true' <<<"$status_out"; then
  echo "Nextcloud still in maintenance mode" >&2
  exit 1
fi
if grep -Eq 'needsDbUpgrade:[[:space:]]*true' <<<"$status_out"; then
  echo "Nextcloud needs DB upgrade" >&2
  exit 1
fi

occ app:install richdocuments || true
occ app:disable richdocuments
occ app:disable richdocumentscode
occ app:enable richdocuments

# Captured first: grep -q would end the pipe early, and pipefail would fail it.
commands="$(occ list 2>/dev/null || true)"
grep -q richdocuments <<<"$commands" || {
  echo "richdocuments occ commands not available yet" >&2
  exit 1
}

occ config:app:set richdocuments wopi_url --value 'http://collabora:9980'
occ config:app:set richdocuments public_wopi_url --value "$PUBLIC_WOPI_URL"
occ config:app:set richdocuments wopi_callback_url --value "$CALLBACK_URL"
occ config:app:set richdocuments wopi_allowlist --value "0.0.0.0/0"
occ richdocuments:activate-config
echo "Collabora setup completed."
