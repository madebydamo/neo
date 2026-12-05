# disko-vm: run the VM on a persistent qcow2 overlay of the disko images in
# $DISKO_VM_STATE_DIR (images: $NEO_DISKO_IMAGES, runner: $NEO_VM_BIN).
# Absolute: run-*-vm cds away before exec, and its drive path is "$tmp"/<name>.qcow2.
disk_dir=${DISKO_VM_STATE_DIR:-$(pwd)/nixos-disko}
mkdir -p "$disk_dir/base"
tmp=$(cd "$disk_dir" && pwd)
export tmp
# Do not share the ext4 VM's nixos-efi-vars.fd.
export NIX_EFI_VARS="$tmp/efi-vars.fd"

found=0
for img in "$NEO_DISKO_IMAGES"/*.qcow2; do
  [ -f "$img" ] || continue
  found=1
  name=$(basename "$img")
  overlay="$tmp/$name"
  base="$tmp/base/$name"
  if [ -f "$overlay" ]; then
    if [ ! -f "$base" ]; then
      echo "disko-vm: $overlay exists but backing file $base is missing." >&2
      echo "disko-vm: refusing to format a new disk over an existing overlay." >&2
      exit 1
    fi
    echo "disko-vm: reusing $overlay"
    continue
  fi
  echo "disko-vm: creating $overlay (nixos.qcow2 is not used)"
  rm -f "$base.new" "$overlay.new"
  cp --reflink=auto --sparse=always "$img" "$base.new"
  mv "$base.new" "$base"
  # Backing path is relative to the overlay, so the directory can be moved.
  qemu-img create -f qcow2 -b "base/$name" -F qcow2 "$overlay.new"
  mv "$overlay.new" "$overlay"
done
if [ "$found" -eq 0 ]; then
  echo "disko-vm: no qcow2 images in $NEO_DISKO_IMAGES" >&2
  exit 1
fi
exec "$NEO_VM_BIN"/run-*-vm "$@"
