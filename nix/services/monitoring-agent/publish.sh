# One attempt: send the app dashboards, alert rules and agent file to the Monitoring server.
shopt -s nullglob

if [ -n "$NEO_REMOTE" ]; then
  token=$(cat "$NEO_TOKEN_FILE")
  ingest=$NEO_BASE/ingest
  touch "$NEO_STATE"
  for f in "$NEO_DASHBOARD_DIR"/*.json; do
    curl -fsS -o /dev/null -X PUT --data-binary @"$f" -H "Authorization: Bearer $token" \
      "$ingest/dashboards/$NEO_SOURCE/$(basename "$f")"
  done
  while read -r old; do
    [ -n "$old" ] && [ ! -e "$NEO_DASHBOARD_DIR/$old" ] || continue
    curl -sS -o /dev/null -X DELETE -H "Authorization: Bearer $token" "$ingest/dashboards/$NEO_SOURCE/$old" || true
  done <"$NEO_STATE"
  ls "$NEO_DASHBOARD_DIR" >"$NEO_STATE"
  code=$(curl -sS -o /dev/null -w '%{http_code}' -X PUT --data-binary @"$NEO_ALERTS_FILE" -H "Authorization: Bearer $token" \
    "$ingest/alerts/$NEO_SOURCE.json")
  case "$code" in
    2*) ;;
    # A Monitoring server from before app alerts: dashboards still work.
    404) echo "the Monitoring server does not take app alerts yet (update it)" >&2 ;;
    *)
      echo "sending alert rules failed: HTTP $code" >&2
      exit 1
      ;;
  esac
  code=$(curl -sS -o /dev/null -w '%{http_code}' -X PUT --data-binary @"$NEO_AGENT_FILE" -H "Authorization: Bearer $token" \
    "$ingest/agents/$NEO_SOURCE.json")
  case "$code" in
    2*) ;;
    # A Monitoring server from before agent files: it falls back to the last day.
    404) echo "the Monitoring server does not take the list of checked addresses yet (update it)" >&2 ;;
    *)
      echo "sending the list of checked addresses failed: HTTP $code" >&2
      exit 1
      ;;
  esac
  exit 0
fi

mkdir_neo() { install -d -o "$NEO_UID" -g "$NEO_GID" "$@"; }
put() { cmp -s "$1" "$2" || install -m 0644 -o "$NEO_UID" -g "$NEO_GID" "$1" "$2"; }

dest=$NEO_SERVER_APPDATA/apps/$NEO_SOURCE
mkdir_neo "$NEO_SERVER_APPDATA/apps" "$dest"
for f in "$dest"/*.json; do
  [ -e "$NEO_DASHBOARD_DIR/$(basename "$f")" ] || rm -f "$f"
done
for f in "$NEO_DASHBOARD_DIR"/*.json; do
  put "$f" "$dest/$(basename "$f")"
done
mkdir_neo "$NEO_SERVER_APPDATA/alerts"
put "$NEO_ALERTS_FILE" "$NEO_SERVER_APPDATA/alerts/$NEO_SOURCE.json"
mkdir_neo "$NEO_SERVER_APPDATA/agents"
put "$NEO_AGENT_FILE" "$NEO_SERVER_APPDATA/agents/$NEO_SOURCE.json"
