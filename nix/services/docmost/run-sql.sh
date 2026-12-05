# run-sql <marker> <sql-file> [psql args]: one transaction in docmost-db; the
# error goes to the journal, the marker file blocks sign-in (sso.py).
marker=$1
sql=$2
shift 2
if ! output=$(docker exec -i docmost-db psql -U docmost -d docmost -q -1 -v ON_ERROR_STOP=1 \
  -v svc="$SERVICE_EMAIL" "$@" 2>&1 <"$sql"); then
  echo "$output" >&2
  touch "$STATUS_DIR/$marker"
  echo "$marker: SQL failed, Docmost sign-in is blocked" >&2
  exit 1
fi
rm -f "$STATUS_DIR/$marker"
