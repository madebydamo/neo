# Docker refuses to start a container whose device is missing; name it.
# Env: NEO_DEVICES (one path per line).

missing=0
while IFS= read -r dev; do
  [ -n "$dev" ] || continue
  if [ ! -e "$dev" ]; then
    echo "homeassistant: device $dev is not plugged in; plug it in or untick it under USB devices" >&2
    missing=1
  fi
done <<<"$NEO_DEVICES"
exit "$missing"
