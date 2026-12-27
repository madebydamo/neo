#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C.UTF-8

# Boot the QEMU dev VM and run the acceptance smoke test from AGENTS.md:
#   - systemd units active (docker-dufs, docker-swag, docker-tinyauth, neo-web)
#   - internal reachability from SWAG to dufs
#   - public health path returns 200 (bypasses tinyauth)
#   - public UI path returns 302 redirecting to tinyauth
#   - no nginx [emerg] lines in SWAG logs
#   - Docker network isolation: dufs cannot resolve tinyauth
#
# Intended for clean CI checkouts (writes a temporary settings.toml if absent).

DOMAIN="neo.test"
SSH_PORT=2222
HTTPS_PORT=8443
MON_PORT=4444
VM_PID=""
CREATED_SETTINGS=0
LOG_DIR=$(mktemp -d)

ssh_vm() {
  ssh -F /dev/null \
    -i tools/development_ed25519 \
    -p "$SSH_PORT" \
    -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null \
    -o LogLevel=ERROR \
    -o ConnectTimeout=5 \
    root@127.0.0.1 "$@"
}

dump_debug() {
  echo "=== VM smoke test diagnostics ===" >&2
  ssh_vm 'systemctl status --no-pager docker-dufs docker-swag docker-tinyauth neo-web || true' >&2 || true
  ssh_vm 'docker ps -a || true' >&2 || true
  ssh_vm 'docker logs swag 2>&1 | head -n 40 || true' >&2 || true
  ssh_vm 'docker logs swag 2>&1 | tail -n 60 || true' >&2 || true
  ssh_vm 'docker logs tinyauth 2>&1 | tail -n 40 || true' >&2 || true
  ssh_vm 'docker logs dufs 2>&1 | tail -n 40 || true' >&2 || true
  if [ -f "$LOG_DIR/serial.log" ]; then
    echo "=== Serial log tail ===" >&2
    tail -n 60 "$LOG_DIR/serial.log" >&2 || true
  fi
}

cleanup() {
  local rc=$?
  if [ "$rc" -ne 0 ] && [ -n "$VM_PID" ]; then
    dump_debug
  fi
  if [ -n "$VM_PID" ] && kill -0 "$VM_PID" 2>/dev/null; then
    echo "quit" | nc -w 2 127.0.0.1 "$MON_PORT" >/dev/null 2>&1 || true
    for _ in $(seq 1 20); do
      kill -0 "$VM_PID" 2>/dev/null || break
      sleep 1
    done
    kill -9 "$VM_PID" 2>/dev/null || true
    wait "$VM_PID" 2>/dev/null || true
  fi
  if [ "$CREATED_SETTINGS" -eq 1 ]; then
    rm -f settings.toml
  fi
  rm -rf "$LOG_DIR"
}
trap cleanup EXIT

chmod 600 tools/development_ed25519

if [ ! -f ./settings.toml ]; then
  CREATED_SETTINGS=1
  smoke_pass=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
  smoke_hash=$(printf '%s\n' "$smoke_pass" | mkpasswd -m bcrypt -s)
  cat >settings.toml <<EOF
[neo-cli.local]
configPath = "$PWD/build"
neoInput = "git+file:$PWD"
template = "$PWD#homeserver"

[services.system-updater]
enabled = false

[services.docker-updater]
enabled = false

[services.swag]
enabled = true
domain = "$DOMAIN"

[services.swag.autoBan]
jails = []

[services.tinyauth]
enabled = true
users = ["smoke:$smoke_hash"]

[services.dufs]
enabled = true
EOF
fi

echo "== Building VM configuration"
nix run '.#neo' -- nuke
nix run '.#neo' -- init
nix run '.#neo' -- build

echo "== Launching QEMU VM"
unset LD_LIBRARY_PATH
export QEMU_NET_OPTS="hostfwd=tcp::${SSH_PORT}-:22,hostfwd=tcp::${HTTPS_PORT}-:443"
export QEMU_OPTS="-monitor tcp:127.0.0.1:${MON_PORT},server,nowait -display none -serial file:${LOG_DIR}/serial.log"

if [ -f ./build/result/bin/run-nixos-vm ]; then
  ./build/result/bin/run-nixos-vm >"$LOG_DIR/qemu.log" 2>&1 &
else
  DISKO_VM_STATE_DIR="$PWD/nixos-disko" ./build/result/bin/disko-vm >"$LOG_DIR/qemu.log" 2>&1 &
fi
VM_PID=$!

echo "== Waiting for SSH"
for i in $(seq 1 150); do
  if ssh_vm 'echo up' 2>/dev/null | grep -qx up; then
    echo "SSH up after $((i * 2))s"
    break
  fi
  if ! kill -0 "$VM_PID" 2>/dev/null; then
    echo "QEMU exited early:" >&2
    cat "$LOG_DIR/qemu.log" >&2 || true
    exit 1
  fi
  if [ "$i" -eq 150 ]; then
    echo "Timed out waiting for SSH" >&2
    exit 1
  fi
  sleep 2
done

# Seed a self-signed certificate for the test domain (generated on the host so
# the guest needs no openssl) so SWAG skips ACME validation and starts nginx
# immediately in an isolated CI runner.
echo "== Seeding test TLS certificate for *.$DOMAIN"
openssl req -x509 -nodes -newkey rsa:2048 -days 2 \
  -keyout "$LOG_DIR/cert.key" \
  -out "$LOG_DIR/cert.crt" \
  -subj "/CN=$DOMAIN" \
  -addext "subjectAltName=DNS:$DOMAIN,DNS:*.$DOMAIN" 2>/dev/null

ssh_vm "set -euo pipefail
  appdata=/var/neo/DATA/AppData/swag
  for _ in \$(seq 1 30); do
    [ -f \"\$appdata/neo/swag-domains.env\" ] && break
    sleep 1
  done
  mkdir -p \"\$appdata/keys\" \"\$appdata/etc/letsencrypt/live/$DOMAIN\" \"\$appdata/geoip2db\"
"
ssh_vm 'cat >/var/neo/DATA/AppData/swag/keys/cert.crt' <"$LOG_DIR/cert.crt"
ssh_vm 'cat >/var/neo/DATA/AppData/swag/keys/cert.key' <"$LOG_DIR/cert.key"
# Seed a minimal valid empty MaxMind DB (231 bytes, DBIP-Country-Lite v2) so
# SWAG starts nginx even when download.db-ip.com blocks CI runner IPs.
base64 -d <<'EOF' | ssh_vm 'cat >/var/neo/DATA/AppData/swag/geoip2db/dbip-country-lite.mmdb'
AAABAAABAAAAAAAAAAAAAAAAAAAAAKvN701heE1pbmQuY29t6VtiaW5hcnlfZm9ybWF0X21ham9yX3ZlcnNpb26hAltiaW5hcnlfZm9ybWF0X21pbm9yX3ZlcnNpb26gS2J1aWxkX2Vwb2NoBAJlU/EATWRhdGFiYXNlX3R5cGVRREJJUC1Db3VudHJ5LUxpdGVLZGVzY3JpcHRpb27hQmVuTUVtcHR5IHRlc3QgREJKaXBfdmVyc2lvbqEGSWxhbmd1YWdlcwEEQmVuSm5vZGVfY291bnTBAUtyZWNvcmRfc2l6ZaEY
EOF
ssh_vm "set -euo pipefail
  appdata=/var/neo/DATA/AppData/swag
  ln -sf /config/keys/cert.crt \"\$appdata/etc/letsencrypt/live/$DOMAIN/fullchain.pem\"
  ln -sf /config/keys/cert.key \"\$appdata/etc/letsencrypt/live/$DOMAIN/privkey.pem\"
  ln -sf /config/keys/cert.crt \"\$appdata/etc/letsencrypt/live/$DOMAIN/cert.pem\"
  ln -sf /config/keys/cert.crt \"\$appdata/etc/letsencrypt/live/$DOMAIN/chain.pem\"
  env_file=\"\$appdata/neo/swag-domains.env\"
  url=\$(sed -n 's/^URL=//p' \"\$env_file\" 2>/dev/null || echo '$DOMAIN')
  subs=\$(sed -n 's/^SUBDOMAINS=//p' \"\$env_file\" 2>/dev/null || echo '')
  extra=\$(sed -n 's/^EXTRA_DOMAINS=//p' \"\$env_file\" 2>/dev/null || echo '')
  only=\$(sed -n 's/^ONLY_SUBDOMAINS=//p' \"\$env_file\" 2>/dev/null || echo 'false')
  prov=\$(sed -n 's/^CERTPROVIDER=//p' \"\$env_file\" 2>/dev/null || echo 'letsencrypt')
  cat >\"\$appdata/.donoteditthisfile.conf\" <<EOC
ORIGURL=\"\$url\"
ORIGVALIDATION=\"http\"
ORIGSUBDOMAINS=\"\$subs\"
ORIGONLY_SUBDOMAINS=\"\$only\"
ORIGEXTRA_DOMAINS=\"\$extra\"
ORIGSTAGING=\"false\"
ORIGCERTPROVIDER=\"\$prov\"
EOC
  chown -R homeserver:homeserver \"\$appdata/keys\" \"\$appdata/etc\" \"\$appdata/geoip2db\" \"\$appdata/.donoteditthisfile.conf\"
  systemctl restart --no-block docker-swag.service
"

echo "== Waiting for services to become active"
for i in $(seq 1 150); do
  if ssh_vm 'systemctl is-active --quiet docker-dufs docker-swag docker-tinyauth neo-web' \
    && ssh_vm 'docker exec swag curl -fsS -m 5 http://dufs:5000/__dufs__/health >/dev/null 2>&1' \
    && curl -sk -m 5 --resolve "dufs.${DOMAIN}:${HTTPS_PORT}:127.0.0.1" \
         -o /dev/null "https://dufs.${DOMAIN}:${HTTPS_PORT}/__dufs__/health" 2>/dev/null; then
    echo "Services ready after $((i * 2))s"
    break
  fi
  if [ "$i" -eq 150 ]; then
    echo "Timed out waiting for services and SWAG HTTPS" >&2
    exit 1
  fi
  sleep 2
done

echo "== Checking units"
ssh_vm 'systemctl is-active docker-dufs docker-swag docker-tinyauth neo-web'

echo "== Checking internal reachability from SWAG"
ssh_vm 'docker exec swag curl -fsS -m 10 http://dufs:5000/__dufs__/health' >/dev/null

echo "== Checking public health path (expect 200)"
health_code=$(curl -sk -m 20 \
  --resolve "dufs.${DOMAIN}:${HTTPS_PORT}:127.0.0.1" \
  -o /dev/null -w '%{http_code}' \
  "https://dufs.${DOMAIN}:${HTTPS_PORT}/__dufs__/health")
if [ "$health_code" != "200" ]; then
  echo "FAIL: expected 200 on /__dufs__/health, got $health_code" >&2
  exit 1
fi
echo "health: $health_code"

echo "== Checking public UI redirect to tinyauth (expect 302)"
ui_headers=$(curl -sk -m 20 \
  --resolve "dufs.${DOMAIN}:${HTTPS_PORT}:127.0.0.1" \
  -D - -o /dev/null \
  "https://dufs.${DOMAIN}:${HTTPS_PORT}/")
if ! grep -qE '^HTTP/[0-9.]+ 302 ' <<<"$ui_headers"; then
  echo "FAIL: expected 302 on UI root, got:" >&2
  echo "$ui_headers" >&2
  exit 1
fi
if ! grep -qiE "^location:.*tinyauth\\.${DOMAIN}" <<<"$ui_headers"; then
  echo "FAIL: expected redirect to tinyauth.${DOMAIN}, got:" >&2
  echo "$ui_headers" >&2
  exit 1
fi
echo "ui redirect: 302 -> tinyauth.$DOMAIN"

echo "== Checking SWAG logs for [emerg]"
if ssh_vm 'docker logs swag 2>&1' | grep -qi '\[emerg\]'; then
  echo "FAIL: SWAG logged [emerg]" >&2
  exit 1
fi

echo "== Checking Docker network isolation"
if ssh_vm 'docker exec dufs getent hosts tinyauth >/dev/null 2>&1'; then
  echo "FAIL: dufs resolved tinyauth across service networks" >&2
  exit 1
fi
echo "isolation: dufs cannot resolve tinyauth"

echo "VM smoke test passed"
