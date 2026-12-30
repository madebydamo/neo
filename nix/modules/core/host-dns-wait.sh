set -euo pipefail

# Optional positional arg: container unit name (e.g. docker-swag.service).
# When set, this script runs as a container's ExecStartPre: if the VPN DNS key
# is still absent when the deadline expires, it records a fallback marker so
# neo-host-dns-refresh.service restarts the container once the key registers.
fallback_unit="${1:-${NEO_FALLBACK_UNIT:-}}"

resolv="${NEO_RESOLV_CONF:-/etc/resolv.conf}"
# Empty: no private network client to wait for.
key="${NEO_RESOLVCONF_KEY:-}"
expected_ns="${NEO_EXPECTED_NAMESERVER:-}"
deadline_sec="${NEO_KEY_DEADLINE_SEC:-90}"
settle_sec="${NEO_RESOLV_SETTLE_SEC:-5}"
max_wait="${NEO_MAX_WAIT_SEC:-}"
fallback_dir="${NEO_FALLBACK_DIR:-/run/neo/dns-fallback}"
fallback_lock="${NEO_FALLBACK_LOCK:-/run/neo/dns-fallback.lock}"

has_nameserver() {
  [ -r "$resolv" ] && grep -qE '^[[:space:]]*nameserver[[:space:]]+[^[:space:]#]+' "$resolv"
}

has_expected_nameserver() {
  [ -z "$expected_ns" ] && return 0
  [ -r "$resolv" ] && grep -qE "^[[:space:]]*nameserver[[:space:]]+${expected_ns//./\\.}([[:space:]]|\$)" "$resolv"
}

key_seen_at=""

key_ready() {
  [ -z "$key" ] && return 0
  [ -e "$key" ] || return 1
  if [ -z "$key_seen_at" ]; then
    key_seen_at=$SECONDS
  fi
  if has_expected_nameserver; then
    return 0
  fi
  # Key exists; allow resolvconf a brief window to finish updating resolv.conf.
  [ $((SECONDS - key_seen_at)) -ge "$settle_sec" ]
}

ready() {
  has_nameserver || return 1
  key_ready || return 1
  return 0
}

record_fallback_state() {
  [ -n "$key" ] && [ -n "$fallback_unit" ] || return 0
  mkdir -p "$(dirname "$fallback_lock")"
  (
    flock -x 9
    if [ -e "$key" ] && { has_expected_nameserver || { [ -n "$key_seen_at" ] && [ $((SECONDS - key_seen_at)) -ge "$settle_sec" ]; }; }; then
      rm -f "$fallback_dir/$fallback_unit"
      exit 0
    fi
    mkdir -p "$fallback_dir"
    : >"$fallback_dir/$fallback_unit"
    echo "neo-host-dns: $key not registered; starting $fallback_unit with current host resolv.conf (will restart when $key registers)" >&2
  ) 9>"$fallback_lock"
}

deadline=$((SECONDS + deadline_sec))
start=$SECONDS
while ! ready; do
  if [ -n "$key" ] && [ ! -e "$key" ] && [ "$SECONDS" -ge "$deadline" ]; then
    if has_nameserver; then
      if [ -n "$fallback_unit" ]; then
        record_fallback_state
      else
        echo "neo-host-dns: $key did not register within ${deadline_sec}s; containers will use the current host resolv.conf" >&2
      fi
      exit 0
    fi
  fi
  if [ -n "$max_wait" ] && [ $((SECONDS - start)) -ge "$max_wait" ]; then
    echo "neo-host-dns: no nameserver in $resolv" >&2
    exit 1
  fi
  sleep 1
done

# Ready (nameserver and key, if configured): clear any stale fallback marker.
if [ -n "$key" ] && [ -n "$fallback_unit" ]; then
  mkdir -p "$(dirname "$fallback_lock")"
  (
    flock -x 9
    rm -f "$fallback_dir/$fallback_unit"
  ) 9>"$fallback_lock"
fi
