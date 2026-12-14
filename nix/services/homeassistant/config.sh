# Home Assistant refuses requests through a proxy it does not trust (400).
# The configuration file belongs to the user: write a starter file when there is
# none, add the http block when it is missing, never rewrite an existing block.
# Env: NEO_CONFIG_DIR, NEO_UID, NEO_GID, NEO_TRUSTED_PROXY, NEO_PROMETHEUS (1 = add the metrics block).

config="$NEO_CONFIG_DIR/configuration.yaml"

http_block() {
  cat <<EOF
# Added by Neo: the homeserver's reverse proxy passes the visitor's address.
http:
  use_x_forwarded_for: true
  trusted_proxies:
    - $NEO_TRUSTED_PROXY
EOF
}

own() {
  chown "$NEO_UID:$NEO_GID" "$@"
}

mkdir -p "$NEO_CONFIG_DIR"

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
    http_block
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
