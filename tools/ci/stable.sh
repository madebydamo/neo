#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C.UTF-8

# Calculate and build the `stable` branch candidate (docs/design/ci.md#stable).
#
# target = newest state of master that is at least MIN_AGE_DAYS old (by push
#          time from GitHub's activity API) and passed the `ok` check.
# stable = target + open backports not yet in target + `Fixes: <hash>` commits
#          whose target is already in stable.
#
# Exit codes for `prepare`:
#   0  ready (changed=true), unchanged (changed=false), or no_target
#   3  backport conflict (stable left untouched; conflict.md written)
#   1/2 usage or runtime error

usage() {
  cat >&2 <<'EOF'
usage:
  stable.sh prepare [--master-ref REF] [--stable-ref REF] [--repo OWNER/REPO]
                    [--activity FILE] [--passing-file FILE] [--now EPOCH]
                    [--min-age-days N] [--out-dir DIR]
  stable.sh next-tag <YYYY-MM-DD>
EOF
  exit 2
}

next_tag() {
  local date=${1:-}
  [ -n "$date" ] || usage
  local base="stable-$date"
  local tag="$base"
  local n=2
  while git rev-parse --verify --quiet "refs/tags/$tag" >/dev/null; do
    tag="${base}-${n}"
    n=$((n + 1))
  done
  printf '%s\n' "$tag"
}

# Print the last 40-char SHA from a `git cherry-pick -x` footer, if any.
cherry_pick_origin() {
  local commit=$1
  git log -1 --format=%B "$commit" \
    | sed -nE 's/^\(cherry picked from commit ([0-9a-f]{40})\)$/\1/p' \
    | tail -n 1
}

# Print every commit hash referenced by a `Fixes: <hash>` line in the body.
fixes_hashes() {
  local commit=$1
  git log -1 --format=%b "$commit" \
    | sed -nE 's/^[[:space:]]*[Ff]ixes:[[:space:]]*([0-9a-fA-F]{7,40})([^0-9a-fA-F].*)?$/\1/p'
}

json_array() {
  if [ "$#" -eq 0 ]; then
    printf '[]'
  else
    printf '%s\n' "$@" | jq -R . | jq -s .
  fi
}

check_passed() {
  local sha=$1 passing_file=$2 repo=$3
  if [ -n "$passing_file" ]; then
    grep -qxF "$sha" "$passing_file"
    return $?
  fi
  local count
  count=$(gh api "repos/$repo/commits/$sha/check-runs?check_name=ok&per_page=100" \
    --jq '[.check_runs[] | select(.status == "completed" and .conclusion == "success")] | length')
  [ "${count:-0}" -gt 0 ]
}

STABLE_TMP_DIR=""
STABLE_WORKTREE_DIR=""

cleanup_prepare() {
  if [ -n "$STABLE_WORKTREE_DIR" ] && [ -d "$STABLE_WORKTREE_DIR" ]; then
    git worktree remove --force "$STABLE_WORKTREE_DIR" >/dev/null 2>&1 || true
  fi
  if [ -n "$STABLE_TMP_DIR" ] && [ -d "$STABLE_TMP_DIR" ]; then
    rm -rf "$STABLE_TMP_DIR"
  fi
}

prepare() {
  local master_ref="origin/master"
  local stable_ref="origin/stable"
  local repo="${GITHUB_REPOSITORY:-}"
  local activity_file=""
  local passing_file=""
  local now
  now=$(date -u +%s)
  local min_age_days=7
  local out_dir=".stable-out"

  while [ "$#" -gt 0 ]; do
    case "$1" in
      --master-ref) master_ref=${2:?}; shift 2 ;;
      --stable-ref) stable_ref=${2:?}; shift 2 ;;
      --repo) repo=${2:?}; shift 2 ;;
      --activity) activity_file=${2:?}; shift 2 ;;
      --passing-file) passing_file=${2:?}; shift 2 ;;
      --now) now=${2:?}; shift 2 ;;
      --min-age-days) min_age_days=${2:?}; shift 2 ;;
      --out-dir) out_dir=${2:?}; shift 2 ;;
      *) usage ;;
    esac
  done

  if ! git rev-parse --verify --quiet "${master_ref}^{commit}" >/dev/null; then
    echo "master ref not found: $master_ref" >&2
    exit 1
  fi

  mkdir -p "$out_dir"
  local out_abs
  out_abs=$(cd "$out_dir" && pwd)

  STABLE_TMP_DIR=$(mktemp -d)
  STABLE_WORKTREE_DIR=""
  trap cleanup_prepare EXIT

  if [ -z "$activity_file" ]; then
    [ -n "$repo" ] || { echo "--repo or GITHUB_REPOSITORY is required without --activity" >&2; exit 2; }
    activity_file="$STABLE_TMP_DIR/activity.json"
    gh api --paginate "repos/$repo/activity?ref=refs/heads/master&per_page=100" \
      | jq -s 'add // []' >"$activity_file"
  fi

  # 1. Inspect existing stable branch (base on master + backports on top).
  local current_stable="" current_base=""
  local -a existing_originals=()
  local -a existing_manual=()
  local -a existing_all=()
  if current_stable=$(git rev-parse --verify --quiet "${stable_ref}^{commit}"); then
    local c
    while IFS= read -r c; do
      if git merge-base --is-ancestor "$c" "$master_ref"; then
        current_base=$c
        break
      fi
    done < <(git rev-list --first-parent "$current_stable")

    if [ -n "$current_base" ]; then
      local bp orig
      while IFS= read -r bp; do
        orig=$(cherry_pick_origin "$bp")
        if [ -n "$orig" ] && git cat-file -e "${orig}^{commit}" 2>/dev/null; then
          existing_originals+=("$orig")
          existing_all+=("$orig")
        else
          existing_manual+=("$bp")
          existing_all+=("$bp")
        fi
      done < <(git rev-list --reverse "${current_base}..${current_stable}")
    fi
  fi

  # 2. Find newest master push at least min_age_days old whose `ok` check passed.
  local cutoff=$((now - min_age_days * 86400))
  local -a candidates=()
  mapfile -t candidates < <(
    jq -r --argjson cutoff "$cutoff" '
      [ .[]
        | select((.activity_type // "push") != "branch_deletion")
        | select((.after // "") | test("^[0-9a-f]{40}$"))
        | select((.timestamp // "") != "")
        | { sha: .after, ts: (.timestamp | fromdateiso8601) }
        | select(.ts <= $cutoff)
      ]
      | sort_by(.ts) | reverse
      | reduce .[] as $item ([]; if any(.[]; . == $item.sha) then . else . + [$item.sha] end)
      | .[]
    ' "$activity_file"
  )

  local target="" sha
  for sha in "${candidates[@]}"; do
    if git cat-file -e "${sha}^{commit}" 2>/dev/null \
      && git merge-base --is-ancestor "$sha" "$master_ref" \
      && check_passed "$sha" "$passing_file" "$repo"; then
      target=$sha
      break
    fi
  done

  # Never move stable's base backwards behind what stable already contains.
  if [ -z "$target" ] && [ -n "$current_base" ]; then
    target=$current_base
  elif [ -n "$target" ] && [ -n "$current_base" ] && [ "$target" != "$current_base" ]; then
    if git merge-base --is-ancestor "$target" "$current_base"; then
      target=$current_base
    fi
  fi

  if [ -z "$target" ]; then
    jq -n '{status: "no_target", changed: false}' >"$out_abs/result.json"
    echo "No master push is ${min_age_days} days old with passing checks yet."
    return 0
  fi

  # 3. Keep existing backports not yet in target; drop those target already has.
  local -A selected=()
  local -a dropped=()
  local -a extra_originals=()
  local orig
  for orig in "${existing_originals[@]}"; do
    if git merge-base --is-ancestor "$orig" "$target"; then
      dropped+=("$orig")
    else
      selected["$orig"]=1
      if ! git merge-base --is-ancestor "$orig" "$master_ref"; then
        extra_originals+=("$orig")
      fi
    fi
  done

  # 4. Pull forward `Fixes: <hash>` commits in target..master whose target is
  #    already in target or in the selected backports (transitive in master order).
  local -a master_commits=()
  mapfile -t master_commits < <(git rev-list --reverse "${target}..${master_ref}")
  local mc ref fixed
  for mc in "${master_commits[@]}"; do
    [ -z "${selected[$mc]:-}" ] || continue
    while IFS= read -r ref; do
      [ -n "$ref" ] || continue
      fixed=$(git rev-parse --verify --quiet "${ref}^{commit}" || true)
      [ -n "$fixed" ] || continue
      if git merge-base --is-ancestor "$fixed" "$target" || [ -n "${selected[$fixed]:-}" ]; then
        selected["$mc"]=1
        break
      fi
    done < <(fixes_hashes "$mc")
  done

  # Order: selected master commits in chronological master order, then any
  # non-master cherry-picked originals, then manual non-cherry-picked commits.
  local -a planned=()
  local -A is_manual=()
  for mc in "${master_commits[@]}"; do
    if [ -n "${selected[$mc]:-}" ]; then
      planned+=("$mc")
    fi
  done
  for orig in "${extra_originals[@]}"; do
    planned+=("$orig")
  done
  local man
  for man in "${existing_manual[@]}"; do
    planned+=("$man")
    is_manual["$man"]=1
  done

  # 5. Skip rebuild when target and backport sequence match current stable.
  if [ -n "$current_stable" ] && [ "$target" = "$current_base" ] \
    && [ "${#planned[@]}" -eq "${#existing_all[@]}" ]; then
    local same=1 i
    for ((i = 0; i < ${#planned[@]}; i++)); do
      if [ "${planned[$i]}" != "${existing_all[$i]}" ]; then
        same=0
        break
      fi
    done
    if [ "$same" -eq 1 ]; then
      jq -n \
        --arg target "$target" \
        --arg head "$current_stable" \
        --argjson backports "$(json_array "${planned[@]}")" \
        '{status: "unchanged", changed: false, target: $target, head: $head, backports: $backports}' \
        >"$out_abs/result.json"
      echo "stable is already up to date at ${current_stable:0:8} (target ${target:0:8}, ${#planned[@]} backports)."
      return 0
    fi
  fi

  # 6. Build the candidate commit in a detached worktree.
  STABLE_WORKTREE_DIR="$STABLE_TMP_DIR/worktree"
  git worktree add --quiet --detach "$STABLE_WORKTREE_DIR" "$target"

  local pick
  for pick in "${planned[@]}"; do
    local -a cp_args=(-x)
    if [ -n "${is_manual[$pick]:-}" ]; then
      cp_args=()
    fi
    if ! GIT_COMMITTER_NAME="Neo CI" \
         GIT_COMMITTER_EMAIL="neo-ci@users.noreply.github.com" \
         git -C "$STABLE_WORKTREE_DIR" cherry-pick "${cp_args[@]}" "$pick" >/dev/null 2>&1; then
      local -a conflict_files=()
      mapfile -t conflict_files < <(git -C "$STABLE_WORKTREE_DIR" diff --name-only --diff-filter=U)
      local subject
      subject=$(git log -1 --format=%s "$pick")
      git -C "$STABLE_WORKTREE_DIR" cherry-pick --abort >/dev/null 2>&1 || true

      {
        echo "The nightly \`stable\` job stopped because a backport conflicted. \`stable\` was left unchanged."
        echo ""
        echo "- **Target on \`master\`:** \`$target\`"
        if [ -n "$current_stable" ]; then
          echo "- **Current \`stable\`:** \`$current_stable\`"
        fi
        echo "- **Conflicting commit:** \`$pick\` ($subject)"
        if [ "${#conflict_files[@]}" -gt 0 ]; then
          echo "- **Conflicting files:**"
          local f
          for f in "${conflict_files[@]}"; do
            echo "  - \`$f\`"
          done
        fi
        echo ""
        echo "Resolve the conflict on \`stable\` with \`git cherry-pick -x ${pick:0:12}\` or set \`STABLE_HOLD=true\` while fixing \`master\`."
      } >"$out_abs/conflict.md"

      jq -n \
        --arg target "$target" \
        --arg previous "$current_stable" \
        --arg commit "$pick" \
        --arg subject "$subject" \
        --argjson files "$(json_array "${conflict_files[@]}")" \
        '{status: "conflict", changed: false, target: $target, previous: $previous, conflict_commit: $commit, conflict_subject: $subject, conflict_files: $files}' \
        >"$out_abs/result.json"

      echo "CONFLICT applying ${pick:0:8} ($subject) onto ${target:0:8}" >&2
      return 3
    fi
  done

  local candidate
  candidate=$(git -C "$STABLE_WORKTREE_DIR" rev-parse HEAD)
  local has_bundle=false
  if [ "$candidate" != "$target" ]; then
    git -C "$STABLE_WORKTREE_DIR" bundle create "$out_abs/candidate.bundle" HEAD "^$target" >/dev/null 2>&1
    has_bundle=true
  fi

  jq -n \
    --arg target "$target" \
    --arg head "$candidate" \
    --arg previous "$current_stable" \
    --argjson has_bundle "$has_bundle" \
    --argjson backports "$(json_array "${planned[@]}")" \
    --argjson dropped "$(json_array "${dropped[@]}")" \
    '{status: "ready", changed: true, target: $target, head: $head, previous: $previous, has_bundle: $has_bundle, backports: $backports, dropped: $dropped}' \
    >"$out_abs/result.json"

  echo "Prepared stable candidate ${candidate:0:8} (target ${target:0:8}, ${#planned[@]} backports, ${#dropped[@]} dropped)."
}

case "${1:-}" in
  prepare)
    shift
    prepare "$@"
    ;;
  next-tag)
    shift
    next_tag "$@"
    ;;
  *) usage ;;
esac
