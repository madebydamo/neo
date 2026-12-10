# Watchdog for core.ssh.access: locks public SSH when a selected VPN client is
# healthy and reopens it as a fallback while every selected VPN is down.
set -euo pipefail

mode=${NEO_SSH_ACCESS:?NEO_SSH_ACCESS is required}
state_dir=${NEO_STATE_DIR:-/run/neo-ssh-guard}
fail_threshold=${NEO_FAIL_THRESHOLD:-2}
enable_ipv6=${NEO_ENABLE_IPV6:-1}
metrics_file=${NEO_METRICS_FILE:-}
check_timeout=${NEO_CHECK_TIMEOUT:-10}

read -r -a ssh_ports <<<"${NEO_SSH_PORTS:-22}"
if [ "${#ssh_ports[@]}" -eq 0 ]; then
  ssh_ports=(22)
fi

bins=(iptables)
if [ "$enable_ipv6" = "1" ]; then
  bins+=(ip6tables)
fi

check_netbird() {
  local iface=${NEO_NETBIRD_IF:-wt0}
  local cli=${NEO_NETBIRD_CLI:-netbird}
  if ! systemctl is-active --quiet netbird.service; then
    echo "neo-ssh-guard: netbird service is not active" >&2
    return 1
  fi
  if ! ip -4 -o addr show dev "$iface" 2>/dev/null | grep -q 'inet '; then
    echo "neo-ssh-guard: interface $iface has no IPv4 address" >&2
    return 1
  fi
  local status
  if ! status=$(timeout "$check_timeout" "$cli" status --json 2>/dev/null); then
    echo "neo-ssh-guard: netbird status failed or timed out" >&2
    return 1
  fi
  if ! jq -e '.management.connected == true and .signal.connected == true and ((.netbirdIp // "") != "")' >/dev/null 2>&1 <<<"$status"; then
    echo "neo-ssh-guard: netbird management or signal is disconnected" >&2
    return 1
  fi
  return 0
}

check_tailscale() {
  local iface=${NEO_TAILSCALE_IF:-tailscale0}
  local cli=${NEO_TAILSCALE_CLI:-tailscale}
  if ! systemctl is-active --quiet tailscaled.service; then
    echo "neo-ssh-guard: tailscaled service is not active" >&2
    return 1
  fi
  if ! ip -o addr show dev "$iface" scope global 2>/dev/null | grep -q 'inet'; then
    echo "neo-ssh-guard: interface $iface has no address" >&2
    return 1
  fi
  local status
  if ! status=$(timeout "$check_timeout" "$cli" status --json 2>/dev/null); then
    echo "neo-ssh-guard: tailscale status failed or timed out" >&2
    return 1
  fi
  if ! jq -e '.BackendState == "Running" and (.Self.Online // false) == true and ((.TailscaleIPs // []) | length > 0)' >/dev/null 2>&1 <<<"$status"; then
    echo "neo-ssh-guard: tailscale is not running or offline" >&2
    return 1
  fi
  return 0
}

vpn_healthy() {
  case "$mode" in
    netbird) check_netbird ;;
    tailscale) check_tailscale ;;
    both) check_netbird || check_tailscale ;;
    *)
      echo "neo-ssh-guard: unknown mode $mode" >&2
      return 1
      ;;
  esac
}

ensure_chain() {
  local bin
  for bin in "${bins[@]}"; do
    if ! "$bin" -w -n -L nixos-fw >/dev/null 2>&1; then
      continue
    fi
    "$bin" -w -n -L neo-ssh-fallback >/dev/null 2>&1 || "$bin" -w -N neo-ssh-fallback
    if ! "$bin" -w -C nixos-fw -j neo-ssh-fallback 2>/dev/null; then
      "$bin" -w -I nixos-fw 1 -j neo-ssh-fallback
    fi
  done
}

apply_locked() {
  ensure_chain
  local bin
  for bin in "${bins[@]}"; do
    if "$bin" -w -n -L neo-ssh-fallback >/dev/null 2>&1; then
      "$bin" -w -F neo-ssh-fallback
    fi
  done
}

apply_open() {
  ensure_chain
  local bin port
  for bin in "${bins[@]}"; do
    if ! "$bin" -w -n -L neo-ssh-fallback >/dev/null 2>&1; then
      continue
    fi
    for port in "${ssh_ports[@]}"; do
      if ! "$bin" -w -C neo-ssh-fallback -p tcp --dport "$port" -j nixos-fw-accept 2>/dev/null; then
        "$bin" -w -A neo-ssh-fallback -p tcp --dport "$port" -j nixos-fw-accept
      fi
    done
  done
}

write_metrics() {
  local open=$1
  [ -n "$metrics_file" ] || return 0
  local dir
  dir=$(dirname "$metrics_file")
  [ -d "$dir" ] || return 0
  local tmp="${metrics_file}.tmp.$$"
  cat >"$tmp" <<EOF
# HELP neo_ssh_guard_fallback_open Whether SSH was temporarily reopened publicly because the selected VPN is down.
# TYPE neo_ssh_guard_fallback_open gauge
neo_ssh_guard_fallback_open{mode="$mode"} $open
EOF
  chmod 0644 "$tmp"
  mv -f "$tmp" "$metrics_file"
}

mkdir -p "$state_dir"
state_file="$state_dir/state"
fail_file="$state_dir/failures"
want_locked="locked:$mode"
want_open="open:$mode"

prev_state=$(cat "$state_file" 2>/dev/null || true)
failures=$(cat "$fail_file" 2>/dev/null || echo 0)
case "$failures" in
  ''|*[!0-9]*) failures=0 ;;
esac

if vpn_healthy; then
  printf '0\n' >"$fail_file"
  apply_locked
  printf '%s\n' "$want_locked" >"$state_file"
  write_metrics 0
  if [ "$prev_state" != "$want_locked" ]; then
    echo "neo-ssh-guard: VPN healthy ($mode); SSH locked to VPN only"
  fi
else
  failures=$((failures + 1))
  printf '%s\n' "$failures" >"$fail_file"
  if [ "$prev_state" != "$want_locked" ] || [ "$failures" -ge "$fail_threshold" ]; then
    apply_open
    printf '%s\n' "$want_open" >"$state_file"
    write_metrics 1
    if [ "$prev_state" != "$want_open" ]; then
      echo "neo-ssh-guard: VPN unavailable ($mode, failures=$failures); SSH reopened publicly as fallback" >&2
    fi
  else
    write_metrics 0
    echo "neo-ssh-guard: VPN check failed ($failures/$fail_threshold); keeping SSH locked" >&2
  fi
fi
