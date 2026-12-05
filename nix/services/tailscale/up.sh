readarray -t flags <<<"$NEO_FLAGS"
# Not a pipe into grep -q: under pipefail its early exit fails the status call.
status=$(tailscale status --json 2>/dev/null || true)
if [ -n "$NEO_AUTH_KEY_FILE" ] && [ -f "$NEO_AUTH_KEY_FILE" ] && ! grep -q 'BackendState.*Running' <<<"$status"; then
  tailscale up --auth-key="file:$NEO_AUTH_KEY_FILE" "${flags[@]}"
else
  tailscale up "${flags[@]}"
fi
