# Sync Neo-managed SWAG configuration files atomically and, when SWAG is
# already running, reconcile its app-* Docker networks and gracefully reload
# nginx (and fail2ban) with zero downtime.
#
# Never touches certificates (etc/letsencrypt, keys) or SWAG stock files
# (nginx.conf, proxy.conf, ssl.conf, neo-secrets/*).

set_owner() {
  if [ "$(id -u)" = 0 ]; then
    chown "$NEO_UID:$NEO_GID" "$1"
  fi
}

for d in \
  "$APPDATA" \
  "$APPDATA/nginx" \
  "$APPDATA/nginx/proxy-confs" \
  "$APPDATA/nginx/site-confs" \
  "$APPDATA/nginx/conf.d" \
  "$APPDATA/fail2ban" \
  "$APPDATA/geoip2db" \
  "$APPDATA/www" \
  "$APPDATA/www/neo-404" \
  "$APPDATA/www/neo-404/p" \
  "$APPDATA/neo"; do
  mkdir -p "$d"
  set_owner "$d"
  chmod 0755 "$d"
done

jail_changed=0
manifest_path="$APPDATA/neo/managed-files.list"
manifest_tmp="$(mktemp "$APPDATA/neo/managed-files.list.XXXXXX")"
trap 'rm -f "$manifest_tmp"' EXIT

# 1. Atomically write all new/changed Neo-managed files before removing stale ones
#    so a concurrent nginx reload never sees an empty config directory.
while IFS= read -r rel; do
  [ -n "$rel" ] || continue
  src="$CONFIG_TREE/$rel"
  dst="$APPDATA/$rel"
  dst_dir="$(dirname "$dst")"
  if [ ! -d "$dst_dir" ]; then
    mkdir -p "$dst_dir"
    set_owner "$dst_dir"
    chmod 0755 "$dst_dir"
  fi
  printf '%s\n' "$rel" >>"$manifest_tmp"
  if [ -f "$dst" ] && cmp -s "$src" "$dst"; then
    continue
  fi
  tmp="${dst}.neo-tmp.$$"
  cp "$src" "$tmp"
  set_owner "$tmp"
  chmod 0644 "$tmp"
  mv -f "$tmp" "$dst"
  if [ "$rel" = "fail2ban/jail.local" ]; then
    jail_changed=1
  fi
done < <(cd "$CONFIG_TREE" && find -L . -type f | sed 's|^\./||' | LC_ALL=C sort)

# 2. Remove stale files in Neo-owned directories (site-confs, proxy-confs *.conf, www/neo-404).
while IFS= read -r rel; do
  [ -n "$rel" ] || continue
  case "$rel" in *.neo-tmp.*) continue ;; esac
  if [ ! -e "$CONFIG_TREE/nginx/site-confs/$rel" ]; then
    rm -f "$APPDATA/nginx/site-confs/$rel"
  fi
done < <(cd "$APPDATA/nginx/site-confs" && find . -type f | sed 's|^\./||')

while IFS= read -r rel; do
  [ -n "$rel" ] || continue
  case "$rel" in *.neo-tmp.*) continue ;; esac
  if [ ! -e "$CONFIG_TREE/nginx/proxy-confs/$rel" ]; then
    rm -f "$APPDATA/nginx/proxy-confs/$rel"
  fi
done < <(cd "$APPDATA/nginx/proxy-confs" && find . -maxdepth 1 -type f -name '*.conf' | sed 's|^\./||')

while IFS= read -r rel; do
  [ -n "$rel" ] || continue
  case "$rel" in *.neo-tmp.*) continue ;; esac
  if [ ! -e "$CONFIG_TREE/www/neo-404/$rel" ]; then
    rm -f "$APPDATA/www/neo-404/$rel"
  fi
done < <(cd "$APPDATA/www/neo-404" && find . -type f | sed 's|^\./||')

# 3. Remove previously managed files in shared directories (e.g. nginx/conf.d/*)
#    that are no longer declared. Guard paths so certificates can never be touched.
if [ -f "$manifest_path" ]; then
  while IFS= read -r old; do
    [ -n "$old" ] || continue
    case "$old" in
      *..* | /*) continue ;;
      nginx/* | www/* | fail2ban/* | neo/*) ;;
      *) continue ;;
    esac
    if ! grep -Fxq "$old" "$manifest_tmp"; then
      rm -f "$APPDATA/$old"
    fi
  done <"$manifest_path"
fi

# One-time upgrade cleanup from before managed-files.list existed.
if ! grep -Fxq "nginx/conf.d/neo-access-log.conf" "$manifest_tmp"; then
  rm -f "$APPDATA/nginx/conf.d/neo-access-log.conf"
fi

set_owner "$manifest_tmp"
chmod 0644 "$manifest_tmp"
mv -f "$manifest_tmp" "$manifest_path"
trap - EXIT

if [ "${SWAG_CONFIG_SYNC_ONLY:-0}" = 1 ]; then
  exit 0
fi

# 4. If SWAG is not running (boot / stopped), leave startup to docker-swag.service.
if [ "$(docker inspect -f '{{.State.Running}}' "$CONTAINER_NAME" 2>/dev/null || true)" != true ]; then
  echo "SWAG container not running; configs synced for next start"
  exit 0
fi

# 5. Live reconciliation: connect new app-* networks before reloading nginx,
#    disconnect removed app-* networks, and prune now-empty undeclared networks.
desired_file="$APPDATA/neo/swag-networks.list"
if [ -f "$desired_file" ]; then
  while IFS= read -r net; do
    [ -n "$net" ] || continue
    if ! docker network inspect "$net" >/dev/null 2>&1; then
      echo "Network $net missing; running neo-docker-network"
      flock /run/neo-docker-network.lock "$NETWORK_SCRIPT" || true
      break
    fi
  done <"$desired_file"
fi

attached="$(docker inspect -f '{{range $k, $_ := .NetworkSettings.Networks}}{{$k}}{{"\n"}}{{end}}' "$CONTAINER_NAME" 2>/dev/null || true)"

if [ -f "$desired_file" ]; then
  while IFS= read -r net; do
    [ -n "$net" ] || continue
    if ! printf '%s\n' "$attached" | grep -Fxq "$net"; then
      docker network connect "$net" "$CONTAINER_NAME"
      echo "Connected SWAG to network $net"
    fi
  done <"$desired_file"
fi

disconnected=0
while IFS= read -r net; do
  case "$net" in
    app-*) ;;
    *) continue ;;
  esac
  if [ -f "$desired_file" ] && grep -Fxq "$net" "$desired_file"; then
    continue
  fi
  if docker network disconnect "$net" "$CONTAINER_NAME" 2>/dev/null; then
    echo "Disconnected SWAG from network $net"
    disconnected=1
  fi
done <<<"$attached"

if [ "$disconnected" = 1 ]; then
  flock /run/neo-docker-network.lock "$NETWORK_SCRIPT" || true
fi

# 6. Gracefully reload nginx (and fail2ban when jail.local changed).
"$RELOAD_SCRIPT"

if [ "$jail_changed" = 1 ] && docker exec "$CONTAINER_NAME" fail2ban-client ping >/dev/null 2>&1; then
  docker exec "$CONTAINER_NAME" fail2ban-client reload || true
  echo "Reloaded SWAG fail2ban"
fi

# 7. If certificate parameters changed without pre-staging (e.g. --skip-cert-check
#    or direct nixos-rebuild switch), schedule a docker-swag restart so SWAG's
#    certbot issues the updated certificate using the new swag-domains.env.
donotedit_file=""
if [ -f "$APPDATA/.donoteditthisfile.conf" ]; then
  donotedit_file="$APPDATA/.donoteditthisfile.conf"
elif [ -f "$APPDATA/donoteditthisfile.conf" ]; then
  donotedit_file="$APPDATA/donoteditthisfile.conf"
fi

donotedit_val() {
  local key=$1 file=$2
  awk -v k="$key" '
    {
      s = $0
      while (match(s, /[A-Za-z0-9_]+=("[^"]*"|[^[:space:]]*)/)) {
        tok = substr(s, RSTART, RLENGTH)
        eq = index(tok, "=")
        tk = substr(tok, 1, eq - 1)
        tv = substr(tok, eq + 1)
        if (substr(tv, 1, 1) == "\"" && substr(tv, length(tv), 1) == "\"") {
          tv = substr(tv, 2, length(tv) - 2)
        }
        if (tk == k) {
          print tolower(tv)
          exit
        }
        s = substr(s, RSTART + RLENGTH)
      }
    }
  ' "$file"
}

if [ -n "$EXPECT_URL" ] && [ -n "$donotedit_file" ]; then
  cur_url="$(donotedit_val ORIGURL "$donotedit_file")"
  cur_subs="$(donotedit_val ORIGSUBDOMAINS "$donotedit_file")"
  cur_extra="$(donotedit_val ORIGEXTRA_DOMAINS "$donotedit_file")"
  cur_only="$(donotedit_val ORIGONLY_SUBDOMAINS "$donotedit_file")"
  cur_prov="$(donotedit_val ORIGCERTPROVIDER "$donotedit_file")"
  if [ "$cur_url" != "$EXPECT_URL" ] \
    || [ "$cur_subs" != "$EXPECT_SUBDOMAINS" ] \
    || [ "$cur_extra" != "$EXPECT_EXTRA_DOMAINS" ] \
    || [ "$cur_only" != "$EXPECT_ONLY_SUBDOMAINS" ] \
    || [ "$cur_prov" != "$EXPECT_CERTPROVIDER" ]; then
    echo "SWAG certificate parameters differ from .donoteditthisfile.conf (pre-staging was skipped); scheduling docker-swag restart"
    if [ "$(systemctl is-active docker-swag.service 2>/dev/null || true)" = active ] \
      && ! systemctl list-jobs 2>/dev/null | grep -q 'docker-swag\.service'; then
      systemctl restart --no-block docker-swag.service || true
    fi
  fi
fi
