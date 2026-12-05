if [ ! -f "$NEO_SETTINGS" ]; then
  echo "searxng settings.yml not written yet"
  exit 1
fi
want=""
if [ -n "$NEO_TOKEN_FILE" ]; then
  want="$(cat "$NEO_TOKEN_FILE")"
fi
have="$(yq -r '.general.open_metrics // ""' "$NEO_SETTINGS")"
if [ "$have" = "$want" ]; then
  echo "open_metrics up to date"
  exit 0
fi
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
OPEN_METRICS="$want" yq '.general.open_metrics = strenv(OPEN_METRICS)' "$NEO_SETTINGS" >"$tmp"
# Write through the existing file: keeps its owner and mode.
cat "$tmp" >"$NEO_SETTINGS"
echo "open_metrics changed, restarting searxng"
systemctl restart --no-block docker-searxng.service
