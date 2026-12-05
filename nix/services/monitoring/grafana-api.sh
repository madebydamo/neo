# Grafana's API inside its container as the user "neo" (auth proxy header; only SWAG and this host reach Grafana).
grafana_api() { docker exec -i grafana curl -sS -H 'Remote-User: neo' "$@"; }
