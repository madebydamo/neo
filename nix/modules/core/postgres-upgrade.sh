name=$1
image=$2
host_dir=$3
data_path=$4
user=$5
db=$6

cluster_major() {
  local file major best=""
  for file in "$host_dir/PG_VERSION" "$host_dir"/[0-9][0-9]/PG_VERSION; do
    [[ -s $file ]] || continue
    major=$(<"$file")
    if [[ -z $best || $major -gt $best ]]; then best=$major; fi
  done
  echo "$best"
}

old=$(cluster_major)
[[ -n $old ]] || exit 0

if ! docker image inspect "$image" >/dev/null 2>&1; then
  docker pull "$image" >/dev/null
fi
target=$(docker image inspect "$image" --format '{{range .Config.Env}}{{println .}}{{end}}' | sed -n 's/^PG_MAJOR=//p')
if [[ -z $target ]]; then
  echo "$image does not say its PostgreSQL major version; not upgrading the cluster."
  exit 0
fi
((old < target)) || exit 0

ref=${image%%@*}
if [[ ${ref##*/} != *:* ]]; then ref="$ref:latest"; fi
upgrade="$ref-upgrade"
helper="$name-major-upgrade"

echo "Upgrading the PostgreSQL $old cluster in $host_dir to $target with $upgrade."
if ! docker pull "$upgrade" >/dev/null; then
  echo "There is no $upgrade image to upgrade PostgreSQL $old to $target. Set the database image back to a PostgreSQL $old tag, or move the data with a dump and restore." >&2
  exit 1
fi

docker rm -f "$helper" >/dev/null 2>&1 || true
trap 'docker rm -f "$helper" >/dev/null 2>&1 || true' EXIT
docker run -d --name "$helper" --network none \
  -v "$host_dir:$data_path" \
  -e POSTGRES_USER="$user" -e POSTGRES_DB="$db" \
  "$upgrade" >/dev/null

while true; do
  if [[ $(docker inspect -f '{{.State.Running}}' "$helper" 2>/dev/null) != true ]]; then
    docker logs "$helper" 2>&1 | tail -n 80 >&2
    echo "The PostgreSQL $old to $target upgrade failed; the old cluster is still in $host_dir." >&2
    exit 1
  fi
  if [[ $(cluster_major) == "$target" ]] && docker exec "$helper" pg_isready -q -U "$user" -d "$db" 2>/dev/null; then
    break
  fi
  sleep 2
done

docker stop -t 120 "$helper" >/dev/null
docker logs "$helper" 2>&1 | grep -F '[major-upgrade]' || true
echo "PostgreSQL $old was upgraded to $target. The old cluster stays in $host_dir/$old.bak until you delete it."
