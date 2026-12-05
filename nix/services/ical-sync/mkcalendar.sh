# Creates each subscription's calendar on the CalDAV server (MKCALENDAR).
# NEO_CALENDARS: lines "<collection url><TAB><calendar id>"; ids are
# letters, digits, - and _ (asserted), so they need no XML escaping.
auth="$CALDAV_USER:$(cat "$CREDENTIALS_DIRECTORY/password")"

create_calendar() {
  local url="$1"
  local name="$2"
  local body out code
  body='<?xml version="1.0" encoding="utf-8" ?>
<C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:set>
    <D:prop>
      <D:displayname>'"$name"'</D:displayname>
    </D:prop>
  </D:set>
</C:mkcalendar>
'
  out=$(mktemp)
  echo "Ensuring calendar $name exists"
  code=$(curl -sS -o "$out" -w '%{http_code}' \
    -X MKCALENDAR \
    -u "$auth" \
    -H 'Content-Type: application/xml; charset=utf-8' \
    --data "$body" \
    "$url" || true)
  case "$code" in
    200 | 201 | 204 | 207)
      echo "  created ($code)"
      ;;
    405 | 409 | 412 | 423)
      echo "  already present ($code)"
      ;;
    *)
      echo "  MKCALENDAR failed HTTP $code" >&2
      cat "$out" >&2 || true
      rm -f "$out"
      exit 1
      ;;
  esac
  rm -f "$out"
}

while IFS=$'\t' read -r url name; do
  [ -n "$url" ] || continue
  create_calendar "$url" "$name"
done <<<"$NEO_CALENDARS"
