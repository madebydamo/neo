# Gracefully reload SWAG's nginx when the container and nginx are running.
# Used by docker-swag.service ExecReload and by swag-config.service.

if [ "$(docker inspect -f '{{.State.Running}}' "$CONTAINER_NAME" 2>/dev/null || true)" != true ]; then
  echo "SWAG container not running; skipping reload"
  exit 0
fi

if ! docker exec "$CONTAINER_NAME" test -f /config/nginx/nginx.conf 2>/dev/null \
  || ! docker exec "$CONTAINER_NAME" test -f /config/keys/cert.crt 2>/dev/null; then
  echo "SWAG nginx/cert not initialized yet; skipping reload (container startup will load config)"
  exit 0
fi

if ! docker exec "$CONTAINER_NAME" pgrep -x nginx >/dev/null 2>&1; then
  echo "SWAG nginx not started yet; skipping reload (container startup will load config)"
  exit 0
fi

docker exec "$CONTAINER_NAME" nginx -c /config/nginx/nginx.conf -t
docker exec "$CONTAINER_NAME" nginx -c /config/nginx/nginx.conf -s reload
echo "SWAG nginx reloaded"
