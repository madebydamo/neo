# Links each skill of $TREE into $HERMES_HOME/skills and $EXTERNAL_DIR, unless a
# skill of the same name is the user's own, and prunes links to removed skills.
# skill_view resolves both directories and refuses two resolved paths for one name.
skills_dir="$HERMES_HOME/skills"

neo_managed() {
  case "$1" in
    /nix/store/*-neo-hermes-skills/*) return 0 ;;
    *) return 1 ;;
  esac
}

link_store() {
  ln -sfn "$1" "$2"
  chown -h hermes:hermes "$2"
}

# Shadowed names must not stay visible through external_dirs.
drop_external() {
  ext="$EXTERNAL_DIR/$1"
  if [ -L "$ext" ] && neo_managed "$(readlink "$ext" || true)"; then
    rm -f "$ext"
  elif [ -e "$ext" ] || [ -L "$ext" ]; then
    echo "hermes-neo-skills: $ext is not a Neo symlink; refusing to hide a shadowed skill behind it" >&2
    exit 1
  fi
}

mkdir -p "$skills_dir" "$EXTERNAL_DIR"
chown hermes:hermes "$skills_dir" "$EXTERNAL_DIR"
chmod 2770 "$skills_dir"
chmod 0755 "$EXTERNAL_DIR"

if [ -d "$TREE" ]; then
  for src in "$TREE"/*; do
    [ -d "$src" ] || continue
    name=$(basename "$src")
    dest="$skills_dir/$name"
    if [ -L "$dest" ]; then
      target=$(readlink "$dest" || true)
      if ! neo_managed "$target"; then
        drop_external "$name"
        continue
      fi
    elif [ -e "$dest" ]; then
      drop_external "$name"
      continue
    fi
    link_store "$src" "$dest"
    link_store "$src" "$EXTERNAL_DIR/$name"
  done
fi

prune_neo_links() {
  for dest in "$1"/*; do
    [ -L "$dest" ] || continue
    name=$(basename "$dest")
    target=$(readlink "$dest" || true)
    neo_managed "$target" || continue
    if ! grep -Fxq -- "$name" "$NAMES_FILE"; then
      rm -f "$dest"
    fi
  done
}
prune_neo_links "$skills_dir"
prune_neo_links "$EXTERNAL_DIR"
