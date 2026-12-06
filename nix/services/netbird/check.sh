ip2int() {
  local IFS=.
  # shellcheck disable=SC2086 # split the address on dots
  set -- $1
  echo $((($1 << 24) + ($2 << 16) + ($3 << 8) + $4))
}
int2ip() {
  echo "$((($1 >> 24) & 255)).$((($1 >> 16) & 255)).$((($1 >> 8) & 255)).$(($1 & 255))"
}

cidr=$(ip -4 -o addr show dev "$NEO_WG_IF" 2>/dev/null | awk '{print $4}' | head -n1 || true)
if [ -z "$cidr" ]; then
  echo "netbird-check: $NEO_WG_IF has no address yet; is the server in the network?" >&2
  exit 1
fi
addr=${cidr%/*}
bits=${cidr#*/}
mask=$(((0xffffffff << (32 - bits)) & 0xffffffff))
actual="$(int2ip $(($(ip2int "$addr") & mask)))/$bits"

range=$NEO_RANGE
rbits=${range#*/}
rmask=$(((0xffffffff << (32 - rbits)) & 0xffffffff))
if [ $(($(ip2int "$addr") & rmask)) -ne $(($(ip2int "${range%/*}") & rmask)) ]; then
  echo "netbird-check: this server's NetBird address $addr is outside Network address range $range." >&2
  echo "netbird-check: set Network address range to $actual, or the range of the network in its dashboard." >&2
  exit 1
fi
echo "netbird-check: address $addr in $range"

case "$NEO_APP_NAMES" in
  no-dns) echo "netbird-check: App names over NetBird not checked here: Use NetBird DNS is off on this server" ;;
  none) echo "netbird-check: no app name under $NEO_DOMAIN to check" ;;
  check)
    name=$NEO_CHECK_NAME
    answer=$(dig +short +time=3 +tries=2 @"$NEO_RESOLVER" "$name" A | tail -n1 || true)
    if [ "$answer" != "$addr" ]; then
      echo "netbird-check: $name resolves to ${answer:-nothing}, not to this server's NetBird address $addr." >&2
      echo "netbird-check: in the NetBird dashboard, DNS → Zones: add the zone $NEO_DOMAIN with records * and @ (A) → $addr." >&2
      exit 1
    fi
    echo "netbird-check: $name → $addr"
    ;;
esac
