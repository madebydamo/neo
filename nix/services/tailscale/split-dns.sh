conf_dir=/run/tailscale-split-dns
mkdir -p "$conf_dir"
ipv4="$(tailscale ip -4 2>/dev/null | head -n1 || true)"
ipv6="$(tailscale ip -6 2>/dev/null | head -n1 || true)"
if [ -z "$ipv4" ]; then
  echo "tailscale-split-dns: no Tailscale IPv4 yet" >&2
  exit 1
fi
{
  echo "listen-address=$ipv4"
  if [ -n "$ipv6" ]; then
    echo "listen-address=$ipv6"
  fi
  while IFS= read -r name || [ -n "$name" ]; do
    [ -z "$name" ] && continue
    if [ -n "$ipv6" ]; then
      echo "host-record=$name,$ipv4,$ipv6"
    else
      echo "host-record=$name,$ipv4"
    fi
  done <"$NEO_NAMES_FILE"
} >"$conf_dir/zone.conf.tmp"
mv "$conf_dir/zone.conf.tmp" "$conf_dir/zone.conf"
# Never block this unit on dnsmasq: it is ordered Before=dnsmasq (check tailscale-split-dns-restart).
# listen-address= changes need a full restart; reload does not rebind.
if systemctl is-active --quiet dnsmasq.service; then
  systemctl --no-block try-restart dnsmasq.service
fi
