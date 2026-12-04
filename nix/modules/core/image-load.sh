# neo-image-load: copy one Nix-built image (neo.core.containerImages) into Docker.
#
#   neo-image-load NAME TAG COPY_TO
#
# Run by each container's preStart and by the pre-switch preload. COPY_TO is
# the image's nix2container `copyTo` program. One lock per image name, so
# containers that share an image and the switch load it once, and nothing
# happens when NAME:TAG is already in Docker. It never removes an image:
# neo-image-cleanup does that after the switch.
#
# Env: NEO_IMAGE_STATE (lock files, on /run).

name=$1
tag=$2
copy_to=$3
ref="$name:$tag"

mkdir -p "$NEO_IMAGE_STATE"
exec 9>"$NEO_IMAGE_STATE/$name.lock"
flock 9

if docker image inspect "$ref" >/dev/null 2>&1; then
  echo "neo-image: $ref is already loaded"
else
  started=$(date +%s)
  "$copy_to" "docker-daemon:$ref"
  echo "neo-image: $ref loaded in $(($(date +%s) - started)) s"
fi
