# neo-image-load: copy one Nix-built image (neo.core.images) into Docker.
#
#   neo-image-load start   NAME TAG COPY_TO   (docker-<c> preStart)
#   neo-image-load preload NAME TAG COPY_TO   (pre-switch check)
#
# COPY_TO is the image's nix2container `copyTo` program. Both modes take one
# lock per image name, so containers that share an image and the switch load
# it once, and do nothing when NAME:TAG is already in Docker.
#
# start: after the load, removes the other tags of NAME that no container
# uses, except the tag the last preload loaded (NEO_IMAGE_STATE/NAME.next, for
# up to an hour, until a container of that tag starts): an old-generation
# container that restarts while a switch preloads must not delete the new
# image.
#
# preload: records NAME.next and never cleans up (the old containers still run
# on the old tag).
#
# Env: NEO_IMAGE_STATE (lock and .next files, on /run).

mode=$1
name=$2
tag=$3
copy_to=$4
ref="$name:$tag"
state=${NEO_IMAGE_STATE:-/run/neo/images}

mkdir -p "$state"
exec 9>"$state/$name.lock"
flock 9

if [ "$mode" = preload ]; then
  printf '%s\n' "$tag" >"$state/$name.next"
fi

if docker image inspect "$ref" >/dev/null 2>&1; then
  echo "neo-image: $ref is already loaded"
else
  started=$(date +%s)
  "$copy_to" "docker-daemon:$ref"
  echo "neo-image: $ref loaded in $(($(date +%s) - started)) s"
fi

[ "$mode" = start ] || exit 0

# The preloaded tag is protected while a switch may still need it: until a
# container of that tag starts, at most an hour (a switch that failed or ran
# without the preload must not keep an old image forever).
next=
if [ -n "$(find "$state/$name.next" -mmin -60 2>/dev/null)" ]; then
  next=$(cat "$state/$name.next")
fi
if [ "$next" = "$tag" ]; then
  rm -f "$state/$name.next"
fi
in_use=$(docker ps -a --format '{{.Image}}')
docker image ls "$name" --format '{{.Tag}}' | while read -r old; do
  [ "$old" = "$tag" ] && continue
  [ "$old" = "$next" ] && continue
  [ "$old" = "<none>" ] && continue
  grep -qxF "$name:$old" <<<"$in_use" && continue
  # Without -f: an image a container still uses stays (the GC takes it later).
  if docker rmi "$name:$old" >/dev/null 2>&1; then
    echo "neo-image: removed the old tag $name:$old"
  fi
done
