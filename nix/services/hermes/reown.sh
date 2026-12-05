# hermes has no fixed uid: a reinstall (neo restore) may allocate other ids
# than the ones the restored appdata belongs to. Re-own what still carries the
# old ids (the state dir's owner) before anything writes there.
d=$STATE_DIR
if [ -d "$d" ] && u=$(id -u hermes 2>/dev/null); then
  g=$(id -g hermes)
  ou=$(stat -c %u "$d")
  og=$(stat -c %g "$d")
  if [ "$ou" != 0 ] && [ "$ou" != "$u" ]; then
    echo "hermes: re-owning $d from uid $ou to $u"
    find "$d" -xdev -user "$ou" -exec chown -h "$u" {} +
  fi
  if [ "$og" != 0 ] && [ "$og" != "$g" ]; then
    echo "hermes: re-owning $d from gid $og to $g"
    find "$d" -xdev -group "$og" -exec chgrp -h "$g" {} +
  fi
fi
