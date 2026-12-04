# neo-image-cleanup: remove the old tags of the images built with Nix.
#
# Runs once per generation, after the switch has restarted the containers
# (and at boot). For each image name of this system it removes every tag
# except the current one. `docker rmi` without -f: a tag a container still
# uses stays until a later run. Takes the image's load lock, so it never
# races a load. Never fails: a tag it cannot remove only costs disk.
#
# Env: NEO_IMAGE_LIST (lines "NAME TAG COPY_TO"), NEO_IMAGE_STATE (lock files).

if ! timeout 10 docker info >/dev/null 2>&1; then
  echo "neo-image-cleanup: Docker does not answer; nothing removed"
  exit 0
fi

mkdir -p "$NEO_IMAGE_STATE"
while read -r name tag _; do
  [ -n "$name" ] || continue
  (
    flock 9
    docker image ls "$name" --format '{{.Tag}}' | while read -r old; do
      [ "$old" = "$tag" ] && continue
      [ "$old" = "<none>" ] && continue
      if docker rmi "$name:$old" >/dev/null 2>&1; then
        echo "neo-image-cleanup: removed the old tag $name:$old"
      else
        echo "neo-image-cleanup: kept $name:$old (still in use)"
      fi
    done
  ) 9>"$NEO_IMAGE_STATE/$name.lock" || true
done <"$NEO_IMAGE_LIST"
exit 0
