set -euo pipefail
resolv="${NEO_RESOLV_CONF:-/etc/resolv.conf}"
# Empty: no private network client to wait for.
key="${NEO_RESOLVCONF_KEY:-}"
deadline_sec="${NEO_KEY_DEADLINE_SEC:-90}"
max_wait="${NEO_MAX_WAIT_SEC:-}"

has_nameserver() {
  grep -qE '^[[:space:]]*nameserver[[:space:]]+[^[:space:]#]+' "$resolv"
}

ready() {
  has_nameserver || return 1
  if [ -n "$key" ] && [ ! -e "$key" ]; then
    return 1
  fi
  return 0
}

deadline=$((SECONDS + deadline_sec))
start=$SECONDS
while ! ready; do
  if [ -n "$key" ] && [ "$SECONDS" -ge "$deadline" ]; then
    if has_nameserver; then
      echo "neo-host-dns: $key did not register within ${deadline_sec}s; containers will use the current host resolv.conf" >&2
      exit 0
    fi
  fi
  if [ -n "$max_wait" ] && [ $((SECONDS - start)) -ge "$max_wait" ]; then
    echo "neo-host-dns: no nameserver in $resolv" >&2
    exit 1
  fi
  sleep 1
done
