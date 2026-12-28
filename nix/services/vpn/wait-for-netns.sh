# ExecStartPost for the gluetun container unit: stay in "activating" until Docker has created
# the container and its network namespace.
#
# systemd marks the unit started the moment the foreground `docker run` is spawned, which is
# seconds before the container exists. Units ordered `After=` on it — every VPN-routed container,
# through `dependsOn = ["vpn"]` — then fail with
# "joining network namespace of container: No such container: vpn" and only recover on the
# restart retry, leaving the boot flagged degraded. Waiting here closes that window once, for
# every routed service.
#
# A container that never appears is not waited for: the dependents then fail with Docker's own
# error instead of a vague ordering failure.

container="${CONTAINER_NAME:-vpn}"
timeout="${WAIT_SECONDS:-60}"
tries=$((timeout * 5))
waited=0

while [ "$(docker inspect -f '{{.State.Running}}' "$container" 2>/dev/null || true)" != true ]; do
  if [ "$waited" -ge "$tries" ]; then
    echo "container $container is not running after ${timeout}s, not waiting longer" >&2
    exit 0
  fi
  sleep 0.2
  waited=$((waited + 1))
done
