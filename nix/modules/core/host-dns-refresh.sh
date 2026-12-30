set -euo pipefail

resolv="${NEO_RESOLV_CONF:-/etc/resolv.conf}"
key="${NEO_RESOLVCONF_KEY:-}"
expected_ns="${NEO_EXPECTED_NAMESERVER:-}"
settle_sec="${NEO_RESOLV_SETTLE_SEC:-5}"
fallback_dir="${NEO_FALLBACK_DIR:-/run/neo/dns-fallback}"
fallback_lock="${NEO_FALLBACK_LOCK:-/run/neo/dns-fallback.lock}"
systemctl_bin="${NEO_SYSTEMCTL_BIN:-systemctl}"

[ -n "$key" ] || exit 0
[ -e "$key" ] || exit 0
[ -d "$fallback_dir" ] || exit 0

has_nameserver() {
  [ -r "$resolv" ] && grep -qE '^[[:space:]]*nameserver[[:space:]]+[^[:space:]#]+' "$resolv"
}

has_expected_nameserver() {
  [ -z "$expected_ns" ] && return 0
  [ -r "$resolv" ] && grep -qE "^[[:space:]]*nameserver[[:space:]]+${expected_ns//./\\.}([[:space:]]|\$)" "$resolv"
}

# Wait briefly for resolvconf to finish updating resolv.conf after creating the key.
settle_deadline=$((SECONDS + settle_sec))
while [ -e "$key" ]; do
  if has_nameserver && has_expected_nameserver; then
    break
  fi
  if [ "$SECONDS" -ge "$settle_deadline" ]; then
    break
  fi
  sleep 1
done

[ -e "$key" ] || exit 0
has_nameserver || exit 0

# Snapshot and clear pending markers under the shared lock, then release before
# restarting units (container ExecStartPre takes the same lock).
mkdir -p "$(dirname "$fallback_lock")"
pending_file="$(mktemp)"
trap 'rm -f "$pending_file"' EXIT

(
  flock -x 9
  if [ ! -e "$key" ] || ! has_nameserver; then
    exit 0
  fi
  shopt -s nullglob
  for marker in "$fallback_dir"/*; do
    [ -f "$marker" ] || continue
    unit="$(basename "$marker")"
    rm -f "$marker"
    if [[ "$unit" =~ ^[A-Za-z0-9@._-]+\.service$ ]]; then
      printf '%s\n' "$unit" >>"$pending_file"
    fi
  done
) 9>"$fallback_lock"

[ -s "$pending_file" ] || exit 0

to_restart=()
while IFS= read -r unit; do
  [ -n "$unit" ] || continue
  state="$("$systemctl_bin" is-active "$unit" 2>/dev/null || true)"
  case "$state" in
    active | activating | reloading)
      to_restart+=("$unit")
      ;;
  esac
done <"$pending_file"

if [ "${#to_restart[@]}" -eq 0 ]; then
  exit 0
fi

echo "neo-host-dns-refresh: $key registered; restarting ${#to_restart[@]} container(s) started without private DNS: ${to_restart[*]}" >&2
for unit in "${to_restart[@]}"; do
  if ! "$systemctl_bin" restart --no-block "$unit"; then
    echo "neo-host-dns-refresh: failed to queue restart for $unit" >&2
  fi
done
