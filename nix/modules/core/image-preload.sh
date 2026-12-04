# neo-image-preload: the pre-switch check of neo.core.images.
#
# switch-to-configuration runs it from the NEW system before it stops any
# unit, with the new system path and the action as arguments. It copies every
# image of the new system that Docker does not have yet, so the old containers
# keep running during the copy and the switch only restarts them.
#
# It never fails the switch: an image it cannot load is loaded again by the
# container's own start. It removes nothing: the old containers still run on
# the old tags (neo-image-cleanup removes them after the switch).
#
# Env: NEO_IMAGE_LIST (lines "NAME TAG COPY_TO"), NEO_IMAGE_JOBS (parallel
# copies), NEO_IMAGE_TIMEOUT (per image, timeout(1) syntax).

action=${2-}
case "$action" in
  switch | test) ;;
  *) exit 0 ;;
esac

if ! timeout 10 docker info >/dev/null 2>&1; then
  echo "neo-images: Docker does not answer; each container loads its image when it starts"
  exit 0
fi

preload() {
  local rc=0
  timeout "$NEO_IMAGE_TIMEOUT" neo-image-load "$1" "$2" "$3" || rc=$?
  if [ "$rc" -ne 0 ]; then
    echo "neo-images: warning: could not preload $1:$2 (exit $rc); the container loads it when it starts"
  fi
}

echo "neo-images: loading new app images before the switch (apps stay up)"
running=0
while read -r name tag copy_to; do
  [ -n "$name" ] || continue
  if [ "$running" -ge "$NEO_IMAGE_JOBS" ]; then
    wait -n || true
    running=$((running - 1))
  fi
  preload "$name" "$tag" "$copy_to" &
  running=$((running + 1))
done <"$NEO_IMAGE_LIST"
wait || true
exit 0
