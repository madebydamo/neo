# Static ExecStartPost for docker-swag.service: attach the per-service app-*
# networks listed in $NETWORKS_FILE once the swag container is running.
# Kept static (no network list baked in) so adding or removing apps never
# changes docker-swag.service or restarts the container.

while [ "$(docker inspect -f '{{.State.Running}}' "$CONTAINER_NAME" 2>/dev/null || true)" != true ]; do
  # If docker run already exited (pull/start failure), stop waiting and let systemd handle it.
  if [ -n "${MAINPID:-}" ] && ! kill -0 "$MAINPID" 2>/dev/null; then
    exit 0
  fi
  sleep 0.2
done

if [ ! -f "$NETWORKS_FILE" ]; then
  exit 0
fi

attached="$(docker inspect -f '{{range $k, $_ := .NetworkSettings.Networks}}{{$k}}{{"\n"}}{{end}}' "$CONTAINER_NAME" 2>/dev/null || true)"

while IFS= read -r net; do
  [ -n "$net" ] || continue
  if printf '%s\n' "$attached" | grep -Fxq "$net"; then
    continue
  fi
  if docker network connect "$net" "$CONTAINER_NAME" 2>/dev/null; then
    echo "Attached SWAG to network $net"
  elif docker inspect -f '{{range $k, $_ := .NetworkSettings.Networks}}{{$k}}{{"\n"}}{{end}}' "$CONTAINER_NAME" 2>/dev/null | grep -Fxq "$net"; then
    # Connected concurrently (e.g. by swag-config).
    continue
  else
    echo "WARNING: could not attach SWAG to network $net" >&2
  fi
done <"$NETWORKS_FILE"
