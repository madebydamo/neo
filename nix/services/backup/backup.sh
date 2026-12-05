# Neo backup (docs/design/backup-restore.md §2). Runs as root from backup.service:
# one snapshot, then a copy of it to every destination in turn. A destination
# that fails is reported, the next one still runs, and it is tried again later
# in the same run (NEO_RERUN_WAITS).
#
# Env (set by default.nix):
#   NEO_DESTINATIONS newline-separated name=file, in run order; each file sets
#                    the destination's variables below
#   NEO_ZFS_ACTIVE   newline-separated names of the enabled zfs destinations
#   NEO_ZFS_ALL      the same, disabled ones included (their base snapshot stays)
#   NEO_SOURCE_DIR   folder to back up (files, encrypted)
#   NEO_ROOT         neo.core.volumes.root, mountpoint of NEO_DATASET
#   NEO_DATASET      local ZFS dataset holding NEO_ROOT ("" without Disko)
#   NEO_EXCLUDES     newline-separated excludes below NEO_SOURCE_DIR (files, encrypted)
#   NEO_HOSTNAME     restic snapshot host (encrypted)
#   NEO_HOST_KEY     SSH host key: opens neo-backup.age, and a recipient of it (encrypted)
#   NEO_RECIPIENTS   newline-separated admin ssh-ed25519 keys (with comment), recipients of neo-backup.age (encrypted)
#   NEO_ROTATE       true: new data key and repository for every encrypted
#                    destination, the others are skipped (backup-rotate-key.service)
#   NEO_METRICS_DIR  node exporter textfile folder: neo-backup.prom there holds
#                    the last run and last success per destination (monitoring)
#   NEO_RERUN_WAITS  space-separated seconds: failed destinations run again after
#                    each wait, from the same snapshot ("" = no second round)
#
# Per destination:
#   NEO_NAME         its name in destinations.<name>
#   NEO_TARGET       ssh | disk
#   NEO_FORMAT       files | encrypted | zfs
#   NEO_STORE        true: a Neo backup store (gets neo-backup.last, and
#                    neo-backup.recipients next to an encrypted backup)
#   NEO_DEST         remotePath (files, encrypted)
#   NEO_DEST_DATASET dataset (zfs)
#   NEO_KEEP_HOURLY, NEO_KEEP_DAILY, NEO_KEEP_WEEKLY, NEO_KEEP_MONTHLY, NEO_KEEP_YEARLY
#                    retention at the destination (zfs, encrypted): the newest
#                    backup of each hour/day/… within that many of them,
#                    counted back from the newest backup; 0 = off
#   NEO_SSH_DEST     user@host (ssh)
#   NEO_SSH          ssh command line with key and options (ssh)
#   NEO_LOG          rsync / restic log file

PREFIX=neo-backup-
snap=""
pruned=0
state_dir=${STATE_DIRECTORY:-/var/lib/neo-backup}

log() { echo "backup${NEO_NAME:+ [$NEO_NAME]}: $*"; }
die() {
  echo "backup${NEO_NAME:+ [$NEO_NAME]}: $*" >&2
  exit 1
}

# Commands at the destination: over SSH, or here for a disk.
at_dest() {
  if [ "$NEO_TARGET" = ssh ]; then
    "${ssh_cmd[@]}" "$NEO_SSH_DEST" "$(printf '%q ' "$@")"
  else
    "$@"
  fi
}

# An interrupted run: the snapshot goes unless a ZFS destination got it.
cleanup() {
  [ "$pruned" = 0 ] && [ -n "$snap" ] || return 0
  grep -qsx "$snap" "$state_dir"/zfs-base-* || zfs destroy "$NEO_DATASET@$snap" 2>/dev/null || true
}
trap cleanup EXIT

take_snapshot() {
  snap="$PREFIX$(date -u +%Y%m%d-%H%M%S)"
  # A second run within the same second (manual start right after the timer).
  if zfs list -H "$NEO_DATASET@$snap" >/dev/null 2>&1; then
    sleep 1
    snap="$PREFIX$(date -u +%Y%m%d-%H%M%S)"
  fi
  zfs snapshot "$NEO_DATASET@$snap"
  log "snapshot $NEO_DATASET@$snap"
}

# Folder to copy: on ZFS the same folder frozen in this run's snapshot,
# <root>/.zfs/snapshot/<snap>/<path below root>. Sets src.
source_folder() {
  src="$NEO_SOURCE_DIR"
  if [ -n "$snap" ]; then
    local rel="${NEO_SOURCE_DIR#"$NEO_ROOT"}"
    src="$NEO_ROOT/.zfs/snapshot/$snap$rel"
  fi
}

# A disk destination must be a mounted disk, not the system disk.
check_disk_dest() {
  case "$NEO_DEST" in
  /*) ;;
  *) die "on a disk, the backup folder must be an absolute path ($NEO_DEST)" ;;
  esac
  mkdir -p "$NEO_DEST"
  if [ "$(findmnt -nvo TARGET --target "$NEO_DEST")" = / ]; then
    die "$NEO_DEST is on the system disk: is the backup disk mounted?"
  fi
}

backup_files() {
  local src name dest
  name=$(basename "$NEO_SOURCE_DIR")
  source_folder
  if [ "$NEO_TARGET" = disk ]; then
    check_disk_dest
    dest="$NEO_DEST/$name/"
  else
    dest="$NEO_SSH_DEST:${NEO_DEST:+$NEO_DEST/}$name/"
  fi

  local args=(-aH --numeric-ids --delete --mkpath --chmod=Du+w --info=stats2)
  [ "$NEO_TARGET" = ssh ] && args+=(-z -e "$NEO_SSH")
  while IFS= read -r e; do
    [ -n "$e" ] && args+=(--exclude "$e")
  done <<<"${NEO_EXCLUDES:-}"

  log "copying $NEO_SOURCE_DIR to $dest"
  if rsync "${args[@]}" "$src/" "$dest" >"$NEO_LOG" 2>&1 || unstick_and_retry "${args[@]}" "$src/" "$dest"; then
    tail -n 20 "$NEO_LOG"
    log "done"
  else
    tail -n 40 "$NEO_LOG" >&2
    die "rsync failed, see $NEO_LOG"
  fi
}

# Remotes holding a read-only dir (e.g. copied out of /nix/store) that later
# became a symlink or file: rsync cannot delete inside it. Make it writable and
# retry once. Logged paths are relative to the destination folder.
unstick_and_retry() {
  local stuck=() d base
  base=${NEO_DEST:+$NEO_DEST/}$(basename "$NEO_SOURCE_DIR")
  while IFS= read -r d; do
    [ -n "$d" ] && stuck+=("$base/$d")
  done < <(sed -n 's/^rsync: \[generator\] delete_file: unlink(\(.*\)) failed: Permission denied (13)$/\1/p' "$NEO_LOG" |
    while IFS= read -r f; do dirname -- "$f"; done | sort -u)
  [ "${#stuck[@]}" -gt 0 ] || return 1
  log "making read-only folders at the destination writable: ${stuck[*]}"
  if [ "$NEO_TARGET" = disk ]; then
    (cd / && chmod u+w "${stuck[@]}")
  else
    at_dest chmod u+w "${stuck[@]}"
  fi
  rsync "$@" >>"$NEO_LOG" 2>&1
}

# Time of a backup snapshot from its name (UTC), for date -d.
snap_time() {
  [[ $1 =~ ^$PREFIX([0-9]{4})([0-9]{2})([0-9]{2})-([0-9]{2})([0-9]{2})([0-9]{2})$ ]] || return 1
  printf '%s-%s-%s %s:%s:%s\n' "${BASH_REMATCH[@]:1:6}"
}

# Which of the snapshot names on stdin (newest first) a ZFS destination keeps:
# the newest, and the newest of each hour/day/week/month/year within
# NEO_KEEP_<interval> of them, counted back from the newest. The same rule as
# restic forget --keep-within-<interval> for the encrypted format. A name that
# is not a backup time is kept.
zfs_keep() {
  local names=() s t latest="" rule kind fmt unit var n cutoff key last
  mapfile -t names
  for s in "${names[@]}"; do
    if ! t=$(snap_time "$s"); then
      [ -z "$s" ] || printf '%s\n' "$s"
    elif [ -z "$latest" ]; then
      latest=$t
      printf '%s\n' "$s"
    fi
  done
  [ -n "$latest" ] || return 0
  for rule in "HOURLY %Y%m%d%H hours" "DAILY %Y%m%d days" "WEEKLY %G%V weeks" "MONTHLY %Y%m months" "YEARLY %Y years"; do
    read -r kind fmt unit <<<"$rule"
    var=NEO_KEEP_$kind
    n=${!var:-0}
    [ "$n" -gt 0 ] || continue
    cutoff=$(TZ=UTC date -d "$latest $n $unit ago" +%s)
    last=""
    for s in "${names[@]}"; do
      t=$(snap_time "$s") || continue
      [ "$(TZ=UTC date -d "$t" +%s)" -gt "$cutoff" ] || continue
      key=$(TZ=UTC date -d "$t" +"$fmt")
      [ "$key" != "$last" ] || continue
      last=$key
      printf '%s\n' "$s"
    done
  done
}

backup_zfs() {
  [ -n "$snap" ] || die "ZFS format needs the ZFS disk layout (Disko) on this server"
  [ -n "$NEO_DEST_DATASET" ] || die "set the destination dataset for the ZFS format"
  local pool=${NEO_DEST_DATASET%%/*} imported=0
  if [ "$NEO_TARGET" = disk ] && ! zpool list -H "$pool" >/dev/null 2>&1; then
    zpool import -N "$pool" || die "pool $pool not found: is the backup disk attached?"
    imported=1
  fi

  # Newest snapshot both sides have: base of the incremental send.
  local remote base="" s
  if remote=$(at_dest zfs list -H -t snapshot -o name -s createtxg -d 1 "$NEO_DEST_DATASET" 2>/dev/null); then
    remote=$(printf '%s\n' "$remote" | sed -n "s|^.*@\($PREFIX.*\)\$|\1|p")
    for s in $(zfs list -H -t snapshot -o name -S createtxg -d 1 "$NEO_DATASET" | sed -n "s|^.*@\($PREFIX.*\)\$|\1|p"); do
      if printf '%s\n' "$remote" | grep -qx "$s"; then
        base=$s
        break
      fi
    done
    [ -n "$base" ] || die "$NEO_DEST_DATASET exists but shares no backup snapshot with $NEO_DATASET; refusing to overwrite it (rename or destroy it at the destination for a fresh full backup)"
  else
    at_dest zfs list -H -o name "$pool" >/dev/null 2>&1 || die "pool $pool not found at the destination"
  fi

  local send=(zfs send) recv=(zfs recv -u -F -o canmount=noauto -o com.sun:auto-snapshot=false "$NEO_DEST_DATASET")
  if [ -n "$base" ]; then
    send+=(-i "@$base")
    log "incremental send $base → $snap to $NEO_DEST_DATASET"
  else
    log "full send $snap to $NEO_DEST_DATASET (first backup)"
    # Parents of the destination dataset.
    local parent=${NEO_DEST_DATASET%/*}
    [ "$parent" = "$NEO_DEST_DATASET" ] || at_dest zfs create -p -o canmount=off "$parent" 2>/dev/null || true
  fi
  send+=("$NEO_DATASET@$snap")

  if [ "$NEO_TARGET" = ssh ]; then
    "${send[@]}" | "${ssh_cmd[@]}" "$NEO_SSH_DEST" "$(printf '%q ' "${recv[@]}")" || die "zfs send/recv failed"
  else
    "${send[@]}" | "${recv[@]}" || die "zfs send/recv failed"
  fi

  # The next base of this destination (prune_snapshots keeps it here).
  echo "$snap" >"$state_dir/zfs-base-$NEO_NAME"
  # There: what the retention keeps (the new one always).
  local names keep
  names=$(at_dest zfs list -H -t snapshot -o name -s createtxg -d 1 "$NEO_DEST_DATASET" | sed -n "s|^.*@\($PREFIX.*\)\$|\1|p" | sort -r)
  keep=$(zfs_keep <<<"$names")
  for s in $names; do
    grep -qx -- "$s" <<<"$keep" || at_dest zfs destroy "$NEO_DEST_DATASET@$s" || true
  done
  [ "$imported" = 0 ] || zpool export "$pool" || true
  log "done"
}

# --- encrypted: restic + neo-backup.age (docs/design/backup-restore.md §3) ---
#
# At the destination, in the backup folder:
#   neo-backup.age   the data key, age-encrypted to the host key and every admin
#                    ssh-ed25519 key (re-encrypted on every run, so key changes
#                    in System → SSH apply at the next backup)
#   restic-<UTC>/    the restic repository the data key opens
#   neo-backup.next.age  only during a key rotation: the new key, until the
#                    full backup with it is done and it replaces neo-backup.age
# Decrypted: lines version=1, format=restic, repository=restic-<UTC>,
# password=<random>. A header goes up right after `restic init`, before the
# upload, so a run that breaks off resumes in the same repository with the
# same key (restic keeps what was already uploaded). Rotation makes a new key
# and repository, and removes the old one only after the new header is in place.
HEADER=neo-backup.age
NEXT_HEADER=neo-backup.next.age
# Public keys the header is encrypted to, for a backup store: its admin keys
# get read access there (docs/design/backup-restore.md §6, Restore keys).
RECIPIENTS_FILE=neo-backup.recipients
# Snapshot times and sizes (no secrets or paths), for a backup store's portal.
SNAPSHOTS_FILE=neo-backup.snapshots
run_dir=${RUNTIME_DIRECTORY:-/run/backup}

# The backup folder, as sftp and restic see it ("." = the SSH user's home).
enc_dir() {
  local d=${NEO_DEST%/}
  echo "${d:-.}"
}

# sftp with the backup's ssh command (its options are ssh's, e.g. -p 2222).
sftp_batch() {
  sftp -q -S "$run_dir/ssh" -b - "$NEO_SSH_DEST"
}

ssh_wrapper() {
  printf '#!/bin/sh\nexec %s "$@"\n' "$NEO_SSH" >"$run_dir/ssh"
  chmod 700 "$run_dir/ssh"
}

ensure_enc_dir() {
  if [ "$NEO_TARGET" = disk ]; then
    check_disk_dest
    return
  fi
  local d path="" part
  d=$(enc_dir)
  [ "$d" = . ] && return
  case "$d" in /*) path=/ ;; esac
  # sftp's mkdir has no -p.
  local cmds=""
  IFS=/ read -r -a parts <<<"${d#/}"
  for part in "${parts[@]}"; do
    [ -n "$part" ] || continue
    path="$path$part"
    cmds+="-mkdir \"$path\""$'\n'
    path="$path/"
  done
  printf '%s' "$cmds" | sftp_batch >/dev/null || die "cannot reach $NEO_SSH_DEST over SFTP"
}

# Download header $2 (default $HEADER) to $1; false when there is none.
fetch_header() {
  local out=$1 name=${2:-$HEADER} d
  d=$(enc_dir)
  rm -f "$out"
  if [ "$NEO_TARGET" = disk ]; then
    [ -f "$d/$name" ] || return 1
    cp "$d/$name" "$out"
  else
    printf -- '-get "%s/%s" "%s"\n' "$d" "$name" "$out" | sftp_batch >/dev/null 2>&1 ||
      die "cannot reach $NEO_SSH_DEST over SFTP"
    [ -s "$out" ] || return 1
  fi
}

# Upload $1 as header $2 (default $HEADER): written next to it, then renamed over it.
put_header() {
  local file=$1 name=${2:-$HEADER} d
  d=$(enc_dir)
  if [ "$NEO_TARGET" = disk ]; then
    cp "$file" "$d/$name.tmp"
    sync "$d/$name.tmp"
    mv -f "$d/$name.tmp" "$d/$name"
    return
  fi
  printf -- '-rm "%s/%s.tmp"\nput "%s" "%s/%s.tmp"\nrename "%s/%s.tmp" "%s/%s"\n' \
    "$d" "$name" "$file" "$d" "$name" "$d" "$name" "$d" "$name" | sftp_batch >/dev/null 2>&1 ||
    # Servers without posix-rename refuse to rename over a file.
    printf -- 'rm "%s/%s"\nrename "%s/%s.tmp" "%s/%s"\n' \
      "$d" "$name" "$d" "$name" "$d" "$name" | sftp_batch >/dev/null ||
    die "cannot write $d/$name at $NEO_SSH_DEST"
}

# Delete header $1 if it is there.
remove_header() {
  local d
  d=$(enc_dir)
  if [ "$NEO_TARGET" = disk ]; then
    rm -f "$d/$1"
  else
    printf -- '-rm "%s/%s"\n' "$d" "$1" | sftp_batch >/dev/null 2>&1 || true
  fi
}

# Decrypt downloaded header $1 (named $2 at the destination) with the host key
# and set repo and the password file; false when the host key cannot open it.
open_header() {
  age -d -i "$NEO_HOST_KEY" -o "$run_dir/header" "$1" 2>/dev/null || return 1
  repo=$(sed -n 's/^repository=//p' "$run_dir/header")
  sed -n 's/^password=//p' "$run_dir/header" | tr -d '\n' >"$run_dir/password"
  rm -f "$run_dir/header"
  case "$repo" in restic-*) ;; *) die "$2 names no repository" ;; esac
}

# The repository folders at the destination.
list_repos() {
  local d
  d=$(enc_dir)
  if [ "$NEO_TARGET" = disk ]; then
    find "$d" -mindepth 1 -maxdepth 1 -type d -name 'restic-*' -printf '%f\n'
  else
    printf 'ls -1 "%s"\n' "$d" | sftp_batch 2>/dev/null | sed -n 's|^.*/\{0,1\}\(restic-[^/]*\)/\{0,1\}$|\1|p'
  fi
}

remove_repo() {
  local d
  d=$(enc_dir)
  if [ "$NEO_TARGET" = disk ]; then
    rm -rf "${d:?}/$1"
  elif ! at_dest rm -rf "$d/$1" >/dev/null 2>&1; then
    log "could not remove $d/$1 at $NEO_SSH_DEST (no shell access?): delete it by hand, it holds the data of an old key"
  fi
}

restic_repo() {
  if [ "$NEO_TARGET" = disk ]; then
    echo "$(enc_dir)/$1"
  else
    echo "sftp:$NEO_SSH_DEST:$(enc_dir)/$1"
  fi
}

restic_cmd() {
  local opts=()
  [ "$NEO_TARGET" = ssh ] && opts=(-o "sftp.command=$run_dir/ssh $NEO_SSH_DEST -s sftp")
  RESTIC_PASSWORD_FILE="$run_dir/password" RESTIC_CACHE_DIR="${CACHE_DIRECTORY:-/var/cache/neo-backup}" \
    restic -r "$(restic_repo "$repo")" "${opts[@]}" "$@"
}

# Header recipients: this server and the admins.
recipients() {
  cat "$NEO_HOST_KEY.pub"
  [ -z "${NEO_RECIPIENTS:-}" ] || printf '%s\n' "$NEO_RECIPIENTS"
}

new_key() {
  repo="restic-$(date -u +%Y%m%d-%H%M%S)"
  head -c 32 /dev/urandom | base64 -w0 >"$run_dir/password"
}

# Add the packs of a broken-off upload to the index ($1: why, for the log).
index_leftovers() {
  log "$1: adding what it uploaded to the index (restic repair index)"
  restic_cmd repair index >>"$NEO_LOG" 2>&1 ||
    log "restic repair index failed (see $NEO_LOG): its uploads are sent again"
}

init_repo() {
  restic_cmd init >>"$NEO_LOG" 2>&1 || {
    tail -n 20 "$NEO_LOG" >&2
    die "restic init of $repo failed"
  }
}

# neo-backup.recipients: "server <key>" (this host) and "admin <key>" lines,
# public keys only. The store checks each against the header it sits next to.
recipients_list() {
  echo "# neo-backup.recipients version=1: the keys $HEADER is encrypted to"
  printf 'server %s\n' "$(head -n 1 "$NEO_HOST_KEY.pub")"
  local k
  while IFS= read -r k; do
    [ -z "$k" ] || printf 'admin %s\n' "$k"
  done <<<"${NEO_RECIPIENTS:-}"
}

# Upload header $1 as $HEADER; at a backup store, neo-backup.recipients
# follows it (its failure is only logged: the backup is unaffected, the store
# keeps the admin keys of the last list it got).
put_main_header() {
  put_header "$1"
  [ "${NEO_STORE:-false}" = true ] || return 0
  recipients_list >"$run_dir/recipients.list"
  (put_header "$run_dir/recipients.list" "$RECIPIENTS_FILE") ||
    log "could not write $RECIPIENTS_FILE at the store"
  rm -f "$run_dir/recipients.list"
}

# Plain-text snapshot list (short ID, timestamp, logical size, packed delta —
# no secrets or paths) for a backup store's portal. Failure is logged only.
put_snapshots_list() {
  [ "${NEO_STORE:-false}" = true ] || return 0
  local out="$run_dir/snapshots.list"
  if {
    echo "# neo-backup.snapshots version=1"
    restic_cmd snapshots --json --tag neo 2>>"$NEO_LOG" |
      jq -r '(. // [])[] | [.short_id, .time, (.summary.total_bytes_processed // "-"), (.summary.data_added_packed // "-")] | @tsv'
  } >"$out"; then
    (put_header "$out" "$SNAPSHOTS_FILE") ||
      log "could not write $SNAPSHOTS_FILE at the store"
  else
    log "could not collect snapshot sizes for $SNAPSHOTS_FILE"
  fi
  rm -f "$out"
}

write_header() {
  local out=$1
  recipients >"$run_dir/recipients"
  {
    echo "version=1"
    echo "format=restic"
    echo "repository=$repo"
    echo "password=$(cat "$run_dir/password")"
  } | age -a -R "$run_dir/recipients" -o "$out"
}

backup_encrypted() {
  local src old="" rc=0
  umask 077
  [ "$NEO_TARGET" = disk ] || ssh_wrapper
  ensure_enc_dir

  repo=""
  if fetch_header "$run_dir/header.age"; then
    open_header "$run_dir/header.age" "$HEADER" ||
      die "$(enc_dir)/$HEADER at the destination is not encrypted for this server's key: it belongs to another server or an old key. Pick another Backup folder, or delete that folder's content for a fresh backup."
  fi

  if [ -z "$repo" ]; then
    log "no $HEADER at the destination: new encryption key"
    new_key
    init_repo
    # Up before the upload: a first run that breaks off resumes in this
    # repository. Until its first snapshot, a restore says "no backup yet".
    write_header "$run_dir/header.new"
    put_main_header "$run_dir/header.new"
  elif [ "${NEO_ROTATE:-false}" = true ]; then
    old=$repo
    # An interrupted rotation left its key in the pending header: go on with
    # that repository. The real header keeps opening the old, complete backup.
    if fetch_header "$run_dir/next.age" "$NEXT_HEADER" &&
      open_header "$run_dir/next.age" "$NEXT_HEADER" && [ "$repo" != "$old" ]; then
      log "resuming the key rotation in $repo, then $old is removed"
    else
      log "rotating the encryption key: new repository, full backup, then $old is removed"
      new_key
      init_repo
      write_header "$run_dir/header.new"
      put_header "$run_dir/header.new" "$NEXT_HEADER"
    fi
  fi
  restic_cmd unlock >/dev/null 2>&1 || true

  source_folder
  local args=(backup --host "$NEO_HOSTNAME" --tag neo --group-by "host,tags")
  while IFS= read -r e; do
    e=${e#/}
    e=${e%/}
    [ -n "$e" ] || continue
    # As rsync: a path is below the folder, a plain name matches anywhere.
    case "$e" in */*) args+=(--exclude "$src/$e") ;; *) args+=(--exclude "$e") ;; esac
  done <<<"${NEO_EXCLUDES:-}"

  log "backing up $NEO_SOURCE_DIR to $(restic_repo "$repo") (encrypted)"
  : >"$NEO_LOG"
  # restic writes its index only now and then: packs a broken-off run uploaded
  # after that are in the repository but unknown, and would be sent again.
  # repair index adds them, so the next attempt sends only what is missing.
  local marker="$state_dir/encrypted-$NEO_NAME.incomplete"
  mkdir -p "$state_dir"
  [ ! -e "$marker" ] || index_leftovers "the last backup here broke off"
  touch "$marker"
  # A dropped connection (exit 1, or 11 for a lock) is tried again.
  local attempt=1 attempts=${NEO_ATTEMPTS:-3}
  while :; do
    rc=0
    (cd "$src" && restic_cmd "${args[@]}" .) >>"$NEO_LOG" 2>&1 || rc=$?
    case "$rc" in 0 | 3) break ;; 1 | 11) ;; *) attempt=$attempts ;; esac
    if [ "$attempt" -ge "$attempts" ]; then
      tail -n 40 "$NEO_LOG" >&2
      die "restic backup failed, see $NEO_LOG"
    fi
    log "restic backup broke off (exit $rc, attempt $attempt of $attempts): trying again in ${NEO_RETRY_WAIT:-60} s"
    sleep "${NEO_RETRY_WAIT:-60}"
    restic_cmd unlock >>"$NEO_LOG" 2>&1 || true
    index_leftovers "attempt $attempt broke off"
    attempt=$((attempt + 1))
  done
  # 3: some files could not be read; the snapshot exists without them.
  [ "$rc" != 3 ] || log "some files could not be read (see $NEO_LOG)"
  tail -n 12 "$NEO_LOG"

  # Again, encrypted to the current recipients (System → SSH changes apply
  # now). After a rotation this switches to the new key.
  rm -f "$marker"
  write_header "$run_dir/header.new"
  put_main_header "$run_dir/header.new"
  # A pending rotation is done, or (after a normal run) abandoned: its
  # repository goes below.
  remove_header "$NEXT_HEADER"

  # Retention (zfs_keep is the same rule for the zfs format). --keep-last 1:
  # the newest always stays, also with every interval at 0.
  local policy=(--keep-last 1)
  [ "${NEO_KEEP_HOURLY:-0}" = 0 ] || policy+=(--keep-within-hourly "${NEO_KEEP_HOURLY}h")
  [ "${NEO_KEEP_DAILY:-0}" = 0 ] || policy+=(--keep-within-daily "${NEO_KEEP_DAILY}d")
  [ "${NEO_KEEP_WEEKLY:-0}" = 0 ] || policy+=(--keep-within-weekly "$((NEO_KEEP_WEEKLY * 7))d")
  [ "${NEO_KEEP_MONTHLY:-0}" = 0 ] || policy+=(--keep-within-monthly "${NEO_KEEP_MONTHLY}m")
  [ "${NEO_KEEP_YEARLY:-0}" = 0 ] || policy+=(--keep-within-yearly "${NEO_KEEP_YEARLY}y")
  restic_cmd forget --tag neo --group-by "" "${policy[@]}" --prune >>"$NEO_LOG" 2>&1 ||
    log "removing old backups failed (see $NEO_LOG); the new one is complete"
  put_snapshots_list

  # Old key (rotation), abandoned rotations and leftovers of first runs from
  # before the header went up at the start.
  local r
  for r in $(list_repos); do
    if [ "$r" != "$repo" ]; then
      log "removing $r (no longer opened by $HEADER)"
      remove_repo "$r"
    fi
  done
  [ -z "$old" ] || log "key rotated: $old is gone, $repo uses the new key"
  log "done"
}

# Local backup snapshots, after every destination ran: kept are the newest one
# each ZFS destination received (the base of its next incremental send). While
# an enabled ZFS destination has never received one from this server (first
# run failed, or the machine was restored), older ones stay: one of them may be
# its base.
prune_snapshots() {
  pruned=1
  [ -n "$snap" ] || return 0
  local keep="" unknown=0 f n s
  for f in "$state_dir"/zfs-base-*; do
    [ -e "$f" ] || continue
    n=${f##*/zfs-base-}
    if grep -qx -- "$n" <<<"${NEO_ZFS_ALL:-}"; then
      keep+="$(cat "$f")"$'\n'
    else
      rm -f "$f"
    fi
  done
  while IFS= read -r n; do
    [ -z "$n" ] || [ -e "$state_dir/zfs-base-$n" ] || unknown=1
  done <<<"${NEO_ZFS_ACTIVE:-}"
  for s in $(zfs list -H -t snapshot -o name -d 1 "$NEO_DATASET" | sed -n "s|^.*@\($PREFIX.*\)\$|\1|p"); do
    if grep -qx -- "$s" <<<"$keep"; then
      continue
    elif [ "$s" = "$snap" ] || [ "$unknown" = 0 ]; then
      zfs destroy "$NEO_DATASET@$s" || true
    fi
  done
}

# After a good run to a backup store: neo-backup.last in the backup folder, so
# the store's rescue portal knows the time of the last backup
# (docs/design/backup-store-rescue.md §2). Plain text, no secret. Its failure
# is logged only: the backup itself is done.
put_marker() {
  local f="$run_dir/neo-backup.last"
  printf 'version=1\ntime=%s\nhost=%s\nformat=%s\n' \
    "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "${NEO_HOSTNAME:-}" "$NEO_FORMAT" >"$f"
  [ -x "$run_dir/ssh" ] || ssh_wrapper
  (put_header "$f" neo-backup.last) || log "could not write neo-backup.last at the store"
  rm -f "$f"
}

# One destination, in a subshell: variables, die and the ssh command stay there.
backup_to() {
  # shellcheck source=/dev/null
  . "$1"
  read -r -a ssh_cmd <<<"${NEO_SSH:-}"
  log "starting ($NEO_FORMAT to $NEO_TARGET)"
  if [ "$NEO_TARGET" = ssh ]; then
    # ssh exits 255 only for its own failures (connect, auth). Restricted
    # shells such as rsync.net's reject `true`, so the remote status is ignored.
    local rc=0 err
    err=$(at_dest true 2>&1 >/dev/null) || rc=$?
    [ "$rc" != 255 ] || die "cannot log in to $NEO_SSH_DEST: $err"
  fi
  case "$NEO_FORMAT" in
  files) backup_files ;;
  encrypted) backup_encrypted ;;
  zfs) backup_zfs ;;
  *) die "unknown format $NEO_FORMAT" ;;
  esac
  # ZFS needs no marker: the snapshot name is the time.
  if [ "${NEO_STORE:-false}" = true ] && [ "$NEO_FORMAT" != zfs ]; then
    put_marker
  fi
}

# Status per destination for monitoring: status-<name> in the state folder
# keeps the times across runs; neo-backup.prom lists the current destinations.
#   neo_backup_last_run_timestamp_seconds{destination}      end of the last run
#   neo_backup_last_success_timestamp_seconds{destination}  end of the last good run
#   neo_backup_last_run_failed{destination}                 1 when the last run failed
# A failure to write it is logged only: it never fails the backup.
record_result() {
  local name=$1 ok=$2 now last_success=""
  now=$(date +%s)
  if [ -r "$state_dir/status-$name" ]; then
    last_success=$(sed -n 's/^last_success=\([0-9]*\)$/\1/p' "$state_dir/status-$name")
  fi
  [ "$ok" = 1 ] && last_success=$now
  mkdir -p "$state_dir"
  printf 'last_run=%s\nlast_success=%s\nfailed=%s\n' "$now" "$last_success" "$((1 - ok))" >"$state_dir/status-$name"
}

write_metrics() {
  [ -n "${NEO_METRICS_DIR:-}" ] || return 0
  local out key metric help entry name value
  out="$NEO_METRICS_DIR/neo-backup.prom"
  mkdir -p "$NEO_METRICS_DIR" || return 0
  # One block per metric (the text format wants each metric's lines together).
  {
    for key in last_run last_success failed; do
      case "$key" in
      last_run)
        metric=neo_backup_last_run_timestamp_seconds
        help="End of the last backup run to this destination."
        ;;
      last_success)
        metric=neo_backup_last_success_timestamp_seconds
        help="End of the last successful backup to this destination."
        ;;
      failed)
        metric=neo_backup_last_run_failed
        help="1 when the last backup run to this destination failed."
        ;;
      esac
      echo "# HELP $metric $help"
      echo "# TYPE $metric gauge"
      for entry in "${destinations[@]}"; do
        [ -n "$entry" ] || continue
        name=${entry%%=*}
        [ -r "$state_dir/status-$name" ] || continue
        value=$(sed -n "s/^$key=\([0-9][0-9]*\)\$/\1/p" "$state_dir/status-$name")
        name=${name//\\/\\\\}
        name=${name//\"/\\\"}
        [ -z "$value" ] || echo "$metric{destination=\"$name\"} $value"
      done
    done
  } >"$out.tmp" || {
    log "could not write $out"
    return 0
  }
  mv -f "$out.tmp" "$out" || log "could not write $out"
}

# One backup at a time (the nightly run waits for a key rotation).
exec 9>/run/neo-backup.lock
flock 9

log "starting at $(date)"
mapfile -t destinations <<<"${NEO_DESTINATIONS:-}"
# One moment for every destination.
[ -z "$NEO_DATASET" ] || take_snapshot

# Destinations that fail are tried again later in the same run, from the same
# snapshot (a stalled link often recovers within the hour). NEO_RERUN_WAITS:
# seconds to wait before each extra round. Only the last round's result counts
# for monitoring, so a failure that a later round repairs raises no alert.
read -r -a rerun_waits <<<"${NEO_RERUN_WAITS:-}"
pending=("${destinations[@]}")
failed=()
done_count=0
round=0
while :; do
  failed=()
  for entry in "${pending[@]}"; do
    [ -n "$entry" ] || continue
    name=${entry%%=*}
    file=${entry#*=}
    # shellcheck source=/dev/null
    if [ "${NEO_ROTATE:-false}" = true ] && [ "$(. "$file" && echo "$NEO_FORMAT")" != encrypted ]; then
      continue
    fi
    set +e
    (
      set -e
      backup_to "$file"
    ) </dev/null
    rc=$?
    set -e
    if [ "$rc" = 0 ]; then
      done_count=$((done_count + 1))
      record_result "$name" 1 || true
      write_metrics || true
    else
      log "backup to $name failed, going on with the next destination"
      failed+=("$entry")
    fi
  done
  [ "${#failed[@]}" -gt 0 ] && [ "$round" -lt "${#rerun_waits[@]}" ] || break
  wait=${rerun_waits[$round]}
  round=$((round + 1))
  log "trying ${failed[*]%%=*} again in $((wait / 60)) min (round $((round + 1)) of $((${#rerun_waits[@]} + 1)))"
  sleep "$wait"
  pending=("${failed[@]}")
done
for entry in "${failed[@]}"; do
  record_result "${entry%%=*}" 0 || true
done
[ "${#failed[@]}" = 0 ] || write_metrics || true
prune_snapshots

if [ "${#failed[@]}" -gt 0 ]; then
  die "$done_count destination(s) done, failed: ${failed[*]%%=*}"
fi
log "all $done_count destination(s) done"
