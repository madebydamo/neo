#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C.UTF-8

# Rebase `dev` onto `master` so `dev` always contains every commit from
# `master`, while keeping `dev`-only commits rebased cleanly on top
# (docs/design/ci.md#branches). Never pushes or mutates `master`.
#
# Exit codes:
#   0  ready (changed=true) or unchanged (changed=false)
#   3  rebase conflict (dev left untouched; conflict.md written)
#   1/2 usage or runtime error

usage() {
  cat >&2 <<'EOF'
usage:
  sync-dev.sh [--master-ref REF] [--dev-ref REF] [--out-dir DIR]
EOF
  exit 2
}

json_array() {
  if [ "$#" -eq 0 ]; then
    printf '[]'
  else
    printf '%s\n' "$@" | jq -R . | jq -s .
  fi
}

SYNC_TMP_DIR=""
SYNC_WORKTREE_DIR=""

cleanup() {
  if [ -n "$SYNC_WORKTREE_DIR" ] && [ -d "$SYNC_WORKTREE_DIR" ]; then
    git worktree remove --force "$SYNC_WORKTREE_DIR" >/dev/null 2>&1 || true
  fi
  if [ -n "$SYNC_TMP_DIR" ] && [ -d "$SYNC_TMP_DIR" ]; then
    rm -rf "$SYNC_TMP_DIR"
  fi
}
trap cleanup EXIT

main() {
  local master_ref="origin/master"
  local dev_ref="origin/dev"
  local out_dir=".sync-dev-out"

  while [ "$#" -gt 0 ]; do
    case "$1" in
      --master-ref) master_ref=${2:?}; shift 2 ;;
      --dev-ref) dev_ref=${2:?}; shift 2 ;;
      --out-dir) out_dir=${2:?}; shift 2 ;;
      *) usage ;;
    esac
  done

  if ! git rev-parse --verify --quiet "${master_ref}^{commit}" >/dev/null; then
    echo "master ref not found: $master_ref" >&2
    exit 1
  fi

  local master_sha
  master_sha=$(git rev-parse "${master_ref}^{commit}")

  mkdir -p "$out_dir"
  local out_abs
  out_abs=$(cd "$out_dir" && pwd)

  # Case 1: dev does not exist yet -> initialize at master.
  if ! git rev-parse --verify --quiet "${dev_ref}^{commit}" >/dev/null; then
    jq -n \
      --arg status "ready" \
      --arg action "init" \
      --arg master "$master_sha" \
      --arg head "$master_sha" \
      '{status: $status, action: $action, changed: true, master: $master, old_dev: null, head: $head, has_bundle: false, rebased_commits: []}' \
      >"$out_abs/result.json"
    exit 0
  fi

  local dev_sha
  dev_sha=$(git rev-parse "${dev_ref}^{commit}")

  # Case 2: master is already an ancestor of dev (up to date, with or without extra dev commits).
  if git merge-base --is-ancestor "$master_sha" "$dev_sha"; then
    jq -n \
      --arg status "unchanged" \
      --arg action "noop" \
      --arg master "$master_sha" \
      --arg old_dev "$dev_sha" \
      --arg head "$dev_sha" \
      '{status: $status, action: $action, changed: false, master: $master, old_dev: $old_dev, head: $head, has_bundle: false, rebased_commits: []}' \
      >"$out_abs/result.json"
    exit 0
  fi

  # Case 3: dev is strictly behind master -> clean fast-forward.
  if git merge-base --is-ancestor "$dev_sha" "$master_sha"; then
    jq -n \
      --arg status "ready" \
      --arg action "fast-forward" \
      --arg master "$master_sha" \
      --arg old_dev "$dev_sha" \
      --arg head "$master_sha" \
      '{status: $status, action: $action, changed: true, master: $master, old_dev: $old_dev, head: $head, has_bundle: false, rebased_commits: []}' \
      >"$out_abs/result.json"
    exit 0
  fi

  # Case 4: dev has additional commits on top of an older master -> rebase dev onto master.
  SYNC_TMP_DIR=$(mktemp -d)
  SYNC_WORKTREE_DIR="$SYNC_TMP_DIR/wt"
  git worktree add --quiet --detach "$SYNC_WORKTREE_DIR" "$dev_sha"

  local rebase_err=""
  if ! rebase_err=$(
    git -C "$SYNC_WORKTREE_DIR" \
      -c user.name="Neo Sync Bot" \
      -c user.email="neo-sync-bot@users.noreply.github.com" \
      -c commit.gpgsign=false \
      rebase "$master_sha" 2>&1
  ); then
    local conflicted_files=""
    conflicted_files=$(git -C "$SYNC_WORKTREE_DIR" diff --name-only --diff-filter=U 2>/dev/null || true)
    git -C "$SYNC_WORKTREE_DIR" rebase --abort >/dev/null 2>&1 || true

    # Markdown backticks inside single quotes are literal, not shell expansions.
    # shellcheck disable=SC2016
    {
      printf '# `dev` rebase conflict with `master`\n\n'
      printf 'Automatic rebase of `dev` (`%s`) onto `master` (`%s`) stopped on a conflict. `dev` was left unchanged.\n\n' \
        "${dev_sha:0:12}" "${master_sha:0:12}"
      if [ -n "$conflicted_files" ]; then
        printf '## Conflicted files\n\n'
        while IFS= read -r f; do
          [ -n "$f" ] && printf -- '- `%s`\n' "$f"
        done <<<"$conflicted_files"
        printf '\n'
      fi
      printf '## Git output\n\n```\n%s\n```\n\n' "${rebase_err:0:2500}"
      printf '## How to resolve\n\n```bash\ngit fetch origin\ngit checkout dev\ngit rebase origin/master\ngit push --force-with-lease origin dev\n```\n'
    } >"$out_abs/conflict.md"

    jq -n \
      --arg status "conflict" \
      --arg action "conflict" \
      --arg master "$master_sha" \
      --arg old_dev "$dev_sha" \
      '{status: $status, action: $action, changed: false, master: $master, old_dev: $old_dev, head: null, has_bundle: false, rebased_commits: []}' \
      >"$out_abs/result.json"
    exit 3
  fi

  local new_head
  new_head=$(git -C "$SYNC_WORKTREE_DIR" rev-parse HEAD)

  if ! git -C "$SYNC_WORKTREE_DIR" merge-base --is-ancestor "$master_sha" "$new_head"; then
    echo "invariant failed: master is not an ancestor of rebased dev" >&2
    exit 1
  fi

  local -a rebased=()
  while IFS= read -r c; do
    [ -n "$c" ] && rebased+=("$c")
  done < <(git -C "$SYNC_WORKTREE_DIR" rev-list --reverse "${master_sha}..${new_head}")

  local has_bundle="false"
  if [ "$new_head" != "$master_sha" ]; then
    git -C "$SYNC_WORKTREE_DIR" bundle create "$out_abs/candidate.bundle" "${master_sha}..HEAD" >/dev/null
    has_bundle="true"
  fi

  local rebased_json
  rebased_json=$(json_array "${rebased[@]}")

  jq -n \
    --arg status "ready" \
    --arg action "rebased" \
    --arg master "$master_sha" \
    --arg old_dev "$dev_sha" \
    --arg head "$new_head" \
    --argjson has_bundle "$has_bundle" \
    --argjson rebased "$rebased_json" \
    '{status: $status, action: $action, changed: true, master: $master, old_dev: $old_dev, head: $head, has_bundle: $has_bundle, rebased_commits: $rebased}' \
    >"$out_abs/result.json"
}

main "$@"
