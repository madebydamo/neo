# NixOS allocates the hermes uid/gid per machine, so restored appdata can carry
# the ids of another one. NixOS's users activation already chowns $STATE_DIR
# itself (createHome = true) before this script runs, so check the tree inside
# it rather than the top directory alone.
#
# Leave root-owned files (uid/gid 0) and $STATE_DIR/neo (group homeserver,
# owned by hermes-webhook-secret right after) untouched.
d=$STATE_DIR
if [ -d "$d" ] && u=$(id -u hermes 2>/dev/null); then
  g=$(id -g hermes)
  if [ -n "$(find "$d" -xdev -path "$d/neo" -prune -o ! -user "$u" ! -user 0 -print -quit)" ]; then
    echo "hermes: re-owning files under $d to uid $u"
    find "$d" -xdev -path "$d/neo" -prune -o ! -user "$u" ! -user 0 -exec chown -h "$u" {} +
  fi
  if [ -n "$(find "$d" -xdev -path "$d/neo" -prune -o ! -group "$g" ! -group 0 -print -quit)" ]; then
    echo "hermes: re-owning files under $d to gid $g"
    find "$d" -xdev -path "$d/neo" -prune -o ! -group "$g" ! -group 0 -exec chgrp -h "$g" {} +
  fi
fi
