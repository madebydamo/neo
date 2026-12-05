g() { grafana_api -o /dev/null -w '%{http_code}' -H 'Content-Type: application/json' "$@"; }
api=$NEO_GRAFANA_API
[ "$(g "$api/api/health")" = 200 ]

# On the first start Grafana provisions the alert rules (folder named by title)
# before the dashboard folders (fixed uids) exist, so the rules land in a second
# folder of the same title. Remove such a copy when it holds only Neo's rules.
folders=$(grafana_api "$api/api/folders")
rules=$(grafana_api "$api/api/v1/provisioning/alert-rules")
moved=0
readarray -t entries < <(jq -r 'to_entries[] | "\(.key)\t\(.value)"' "$NEO_FOLDERS_FILE")
for entry in "${entries[@]}"; do
  uid=${entry%%$'\t'*}
  title=${entry#*$'\t'}
  for dup in $(jq -r --arg t "$title" --arg u "$uid" '.[] | select(.title == $t and .uid != $u) | .uid' <<<"$folders"); do
    dashboards=$(grafana_api "$api/api/search?type=dash-db&folderUIDs=$dup" | jq length)
    other=$(jq --arg u "$dup" '[.[] | select(.folderUID == $u and .provenance != "file")] | length' <<<"$rules")
    if [ "$dashboards" != 0 ] || [ "$other" != 0 ]; then
      echo "folder $dup ($title) is a copy of $uid but has content of its own; left alone" >&2
      continue
    fi
    code=$(g -X DELETE "$api/api/folders/$dup?forceDeleteRules=true")
    case "$code" in
      2*)
        echo "removed duplicate folder $dup ($title)"
        moved=1
        ;;
      *)
        echo "removing folder $dup failed: HTTP $code" >&2
        exit 1
        ;;
    esac
  done
done
if [ "$moved" = 1 ]; then
  systemctl restart --no-block docker-grafana.service
  exit 1
fi

home=$(grafana_api "$api/api/org/preferences" | jq -r '.homeDashboardUID // ""')
if [ -z "$home" ]; then
  [ "$(g -X PATCH -d '{"homeDashboardUID":"neo-overview"}' "$api/api/org/preferences")" = 200 ]
  echo "home dashboard set"
fi

[ -n "$NEO_POLICY_FILE" ] || exit 0
current=$(grafana_api "$api/api/v1/provisioning/policies")
root=$(jq -r .receiver <<<"$current")
routes=$(jq '.routes // [] | length' <<<"$current")
# Untouched default: "empty" (Grafana 12+) or "grafana-default-email". A policy Neo
# seeded before the critical route existed (Assistant, no routes) gets that route too.
if [ "$root" = empty ] || [ "$root" = grafana-default-email ] ||
  { [ "$NEO_CRITICAL_ON" = true ] && [ "$root" = Assistant ] && [ "$routes" = 0 ]; }; then
  code=$(g -H 'X-Disable-Provenance: true' -X PUT --data-binary @- "$api/api/v1/provisioning/policies" <"$NEO_POLICY_FILE")
  case "$code" in
    2*) echo "notification policy set" ;;
    *)
      echo "policy failed: HTTP $code" >&2
      exit 1
      ;;
  esac
fi
