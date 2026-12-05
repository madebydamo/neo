key=$(sed -n 's/^CROWDSEC_API_KEY=//p' "$NEO_KEY_FILE")
[ -n "$key" ]
docker exec crowdsec cscli bouncers delete swag >/dev/null 2>&1 || true
# Key on stdin, not in the docker exec command line.
# shellcheck disable=SC2016 # $(cat) runs inside the container
printf '%s' "$key" | docker exec -i crowdsec sh -c 'cscli bouncers add swag -k "$(cat)" >/dev/null'
echo "Registered the SWAG bouncer"
# Fails until SWAG's nginx runs; the retry loop waits for it.
docker exec swag sh -c 'pgrep -x nginx >/dev/null && nginx -c /config/nginx/nginx.conf -s reload'
echo "Reloaded nginx"
