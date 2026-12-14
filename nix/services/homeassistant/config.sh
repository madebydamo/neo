# Home Assistant refuses requests through a proxy it does not trust (400), so the
# reverse proxy address pool has to end up in its HTTP settings.
#
# Where those settings live depends on the version:
#   - up to 2026.11: an `http:` block in configuration.yaml
#   - 2026.12 and newer: the .storage/http store (a user-managed config with a
#     `stable` and a `pending` slot); an http: block is ignored there and raises the
#     repair issue "HTTP YAML configuration is ignored after migration", a hard
#     error from 2027.2.0
#
# 2026.12 also migrates the old block into `pending`, which only a click in the UI
# confirms. Behind the reverse proxy that UI answers 400 (that is the very bug the
# block was there to prevent), so nobody can confirm, Home Assistant reverts to its
# defaults after five minutes and every proxied request keeps failing with 400.
# Writing `stable` ourselves — and marking the YAML migration as done — avoids that.
#
# The configuration file belongs to the user: write a starter file when there is none,
# add the http block when it is missing, never rewrite an existing block. Only the
# block this script adds itself (recognisable by its comment line) is removed.
#
# Env: NEO_CONFIG_DIR, NEO_UID, NEO_GID, NEO_TRUSTED_PROXY,
#      NEO_PROMETHEUS (1 = add the metrics block),
#      NEO_IMAGE (image reference; its version label decides where HTTP settings go).

config="$NEO_CONFIG_DIR/configuration.yaml"
http_store="$NEO_CONFIG_DIR/.storage/http"
http_marker='# Added by Neo: the homeserver'

http_block() {
  cat <<EOF
# Added by Neo: the homeserver's reverse proxy passes the visitor's address.
http:
  use_x_forwarded_for: true
  trusted_proxies:
    - $NEO_TRUSTED_PROXY
EOF
}

store_snippet() {
  cat <<'JSON'
{
  "version": 3,
  "minor_version": 2,
  "key": "http",
  "data": {
    "stable": {
      "server_port": 8123,
      "cors_allowed_origins": ["https://cast.home-assistant.io"],
      "login_attempts_threshold": -1,
      "ip_ban_enabled": true,
      "ssl_profile": "intermediate_v6",
      "use_x_frame_options": true,
      "ssl_peer_certificate_remote": false,
      "error": null,
      "error_message": null
    },
    "pending": null,
    "yaml_migration_done": true
  }
}
JSON
}

own() {
  chown "$NEO_UID:$NEO_GID" "$@"
}

# Is this image new enough to keep its HTTP settings in .storage/http?
uses_http_store() {
  version=$(docker image inspect \
    --format '{{index .Config.Labels "org.opencontainers.image.version"}}' \
    "$NEO_IMAGE" 2>/dev/null || true)
  case "$version" in
    [0-9]*.[0-9]*)
      major=${version%%.*}
      rest=${version#*.}
      minor=${rest%%.*}
      case "$minor" in
        '' | *[!0-9]*) minor=0 ;;
      esac
      if [ "$major" -gt 2026 ] || { [ "$major" -eq 2026 ] && [ "$minor" -ge 12 ]; }; then
        return 0
      fi
      return 1
      ;;
  esac

  # No usable label. Keep using the store when Home Assistant already made one,
  # otherwise stay with the YAML block that older versions read.
  if [ -f "$http_store" ]; then
    return 0
  fi
  echo "homeassistant: cannot read a version from image $NEO_IMAGE, keeping the reverse proxy settings in configuration.yaml" >&2
  return 1
}

# Put the reverse proxy settings into the store. A pending config is dropped: it
# cannot be confirmed from behind the reverse proxy, and Home Assistant discards it
# after five minutes anyway.
write_http_store() {
  mkdir -p "$(dirname "$http_store")"
  tmp=$(mktemp)
  if [ -f "$http_store" ]; then
    jq --arg proxy "$NEO_TRUSTED_PROXY" '
      .version = 3
      | .minor_version = 2
      | .data.stable.use_x_forwarded_for = true
      | .data.stable.trusted_proxies =
          (((.data.stable.trusted_proxies // []) + [$proxy]) | unique)
      | .data.pending = null
      | .data.yaml_migration_done = true
    ' "$http_store" >"$tmp"
    mv "$tmp" "$http_store"
    echo "homeassistant: set the reverse proxy address pool in .storage/http"
  else
    store_snippet >"$tmp"
    jq --arg proxy "$NEO_TRUSTED_PROXY" '
      .data.stable.use_x_forwarded_for = true
      | .data.stable.trusted_proxies = [$proxy]
    ' "$tmp" >"$http_store"
    rm -f "$tmp"
    echo "homeassistant: wrote the HTTP settings to .storage/http"
  fi
  own "$http_store"
  own "$(dirname "$http_store")"
}

# Drop the http block this script added earlier; a block the user wrote stays.
# The block is the marker comment, then `http:` and its tab/space indented body.
remove_http_block() {
  if ! grep -qF "$http_marker" "$config"; then
    return 0
  fi
  tmp=$(mktemp)
  awk -v marker="$http_marker" '
    index($0, marker) == 1 { skip = 1; next }
    skip == 1 && /^http:[[:space:]]*$/ { skip = 2; next }
    skip == 1 { skip = 0 }
    skip == 2 && /^[[:space:]]/ { next }
    skip == 2 { skip = 0 }
    skip == 0 { print }
  ' "$config" >"$tmp"
  mv "$tmp" "$config"
  own "$config"
  echo "homeassistant: removed the http block from configuration.yaml, HTTP settings live in .storage/http now"
}

mkdir -p "$NEO_CONFIG_DIR"

store=0
if uses_http_store; then
  store=1
fi

if [ ! -e "$config" ]; then
  {
    cat <<'EOF'
# Loads the default set of integrations. Do not remove.
default_config:

# Load frontend themes from the themes folder
frontend:
  themes: !include_dir_merge_named themes

automation: !include automations.yaml
script: !include scripts.yaml
scene: !include scenes.yaml

EOF
    if [ "$store" = 0 ]; then
      http_block
    fi
  } >"$config"
  own "$config"
  mkdir -p "$NEO_CONFIG_DIR/themes"
  own "$NEO_CONFIG_DIR/themes"
  if [ ! -e "$NEO_CONFIG_DIR/automations.yaml" ]; then
    echo "[]" >"$NEO_CONFIG_DIR/automations.yaml"
    own "$NEO_CONFIG_DIR/automations.yaml"
  fi
  for f in scripts.yaml scenes.yaml; do
    if [ ! -e "$NEO_CONFIG_DIR/$f" ]; then
      : >"$NEO_CONFIG_DIR/$f"
      own "$NEO_CONFIG_DIR/$f"
    fi
  done
  echo "homeassistant: wrote a starter configuration.yaml"
elif [ "$store" = 1 ]; then
  remove_http_block
  if grep -qE '^http:' "$config"; then
    echo "homeassistant: configuration.yaml has its own http block; Home Assistant 2026.12+ ignores it and keeps reporting that it should be removed" >&2
  fi
elif ! grep -qE '^http:' "$config"; then
  {
    echo
    http_block
  } >>"$config"
  echo "homeassistant: added the reverse proxy settings to configuration.yaml"
elif ! grep -qE '^[[:space:]]+use_x_forwarded_for:[[:space:]]*true' "$config" ||
  ! grep -qF -- "$NEO_TRUSTED_PROXY" "$config"; then
  echo "homeassistant: configuration.yaml has its own http block; it needs use_x_forwarded_for: true and $NEO_TRUSTED_PROXY in trusted_proxies, or the app answers 400 through the reverse proxy" >&2
fi

if [ "$store" = 1 ]; then
  write_http_store
fi

if [ "$NEO_PROMETHEUS" = 1 ]; then
  if ! grep -qE '^prometheus:' "$config"; then
    cat >>"$config" <<'YAML'

# Added by Neo: metrics for the homeserver monitoring. The reverse proxy hides
# them from the Internet.
prometheus:
  requires_auth: false
YAML
    echo "homeassistant: added the prometheus block to configuration.yaml"
  elif ! grep -qE '^[[:space:]]+requires_auth:[[:space:]]*false' "$config"; then
    echo "homeassistant: configuration.yaml has its own prometheus block; without requires_auth: false the monitoring cannot read the metrics" >&2
  fi
fi
