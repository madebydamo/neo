failures_file="$RUNTIME_DIRECTORY/failures"

in_swag() {
  docker exec "$CONTAINER_NAME" "$@" 2>/dev/null
}

while true; do
  if init=$(in_swag pgrep -f init-certbot-config/run); then
    if in_swag pgrep -P "$(paste -sd, <<<"$init")" -x sleep >/dev/null; then
      break
    fi
  elif in_swag pgrep -f '^nginx: master' >/dev/null; then
    rm -f "$failures_file"
    systemctl stop "$RETRY_UNIT.timer" 2>/dev/null || true
    echo "SWAG has a certificate and nginx runs"
    exit 0
  fi
  sleep 5
done

if ! systemctl is-active --quiet "$RETRY_UNIT.timer"; then
  failures=$(($(cat "$failures_file" 2>/dev/null || echo 0) + 1))
  echo "$failures" >"$failures_file"
  minutes=360
  if [ "$failures" -le 7 ]; then
    minutes=$((5 << (failures - 1)))
  fi
  systemd-run --quiet --collect --unit="$RETRY_UNIT" --on-active="${minutes}min" \
    systemctl --no-block try-restart "docker-$CONTAINER_NAME.service"
  echo "Request $failures for the HTTPS certificate failed; the next one is in $minutes minutes" >&2
fi
echo "SWAG has no HTTPS certificate. 'docker logs $CONTAINER_NAME' shows why; restart SWAG to try again now" >&2
exit 1
