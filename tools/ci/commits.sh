#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C.UTF-8

max_subject=100
docs="docs/design/ci.md#commit-messages"

usage() {
  echo "usage: commits.sh <base>..<head> | --message <file>" >&2
  exit 2
}

message_problems() {
  local subject=$1 second=$2 body=$3
  local area='^[A-Za-z0-9_.-]+(\([A-Za-z0-9_., -]+\))?(, ?[A-Za-z0-9_.-]+)*: [^ ]'
  local type='^(feat|feature|fix|bugfix|hotfix|chore|refactor|perf|style|test|tests|revert)(\([^)]*\))?!?: '
  local emoji='\xF0\x9F|\xE2[\x98-\x9E][\x80-\xBF]|\xE2\xAD\x90|\xEF\xB8\x8F'
  local shortcode='(^|[ :]):[a-z0-9_+-]+:( |$)'
  local trailer='^(co-authored-by:.*(@anthropic\.com|@openai\.com|@cursor\.com|copilot)|claude-session:|.*generated with \[?claude)'

  if [[ $subject =~ $type ]]; then
    echo "starts with a change type: name the area instead, for example 'web: …' or 'immich: …'"
  elif ! [[ $subject =~ $area ]]; then
    echo "does not start with an area: write '<area>: <what changes>'"
  fi
  if [ "${#subject}" -gt "$max_subject" ]; then
    echo "first line has ${#subject} characters, the maximum is $max_subject: move details to the body"
  fi
  if [[ $subject =~ $shortcode ]] || LC_ALL=C grep -qP "$emoji" <<<"$subject"; then
    echo "has an emoji in the first line"
  fi
  if [[ $subject == *. ]]; then
    echo "first line ends with a full stop"
  fi
  if [ -n "$second" ]; then
    echo "needs an empty line between the first line and the body"
  fi
  if grep -qiE "$trailer" <<<"$body"; then
    echo "has a trailer or a note from an AI tool"
  fi
}

check_file() {
  local message subject second problems
  if git rev-parse -q --verify MERGE_HEAD >/dev/null 2>&1; then
    return 0
  fi
  message=$(sed '/^# -* >8 -*$/,$d' "$1" | sed '/^#/d')
  subject=$(sed -n 1p <<<"$message")
  second=$(sed -n 2p <<<"$message")
  if [ -z "$subject" ] || [[ $subject =~ ^(fixup|squash|amend)!\  ]]; then
    return 0
  fi
  problems=$(message_problems "$subject" "$second" "$message")
  [ -n "$problems" ] || return 0
  echo "commit message: $subject" >&2
  while IFS= read -r p; do echo "  - $p" >&2; done <<<"$problems"
  echo "Rules: $docs (skip with git commit --no-verify)" >&2
  return 1
}

check_range() {
  local range=$1 failed=0 count=0 commits commit message subject second problems files
  commits=$(git rev-list --reverse "$range")
  for commit in $commits; do
    count=$((count + 1))
    message=$(git log -1 --format=%B "$commit")
    subject=$(sed -n 1p <<<"$message")
    second=$(sed -n 2p <<<"$message")
    if [ "$(git rev-list --no-walk --count --merges "$commit")" -gt 0 ]; then
      problems="is a merge commit: rebase the branch instead"
    else
      problems=$(message_problems "$subject" "$second" "$message")
      files=$(git diff-tree --root --no-commit-id --name-only -r --diff-filter=ACMR "$commit" -- settings.toml secrets.yaml build)
      if [ -n "$files" ]; then
        problems+="${problems:+$'\n'}adds a local file: $(paste -sd' ' <<<"$files")"
      fi
    fi
    [ -n "$problems" ] || continue
    failed=$((failed + 1))
    echo "${commit:0:8} $subject"
    while IFS= read -r p; do
      echo "  - $p"
      if [ -n "${GITHUB_ACTIONS:-}" ]; then
        echo "::error title=Commit ${commit:0:8}::${p//%/%25}"
      fi
    done <<<"$problems"
  done
  if [ "$failed" -gt 0 ]; then
    echo
    echo "$failed of $count commits need a change. Rules: $docs"
    echo "Fix: git rebase -i <base>, mark the commits with 'reword' or 'edit', then git push --force-with-lease"
    return 1
  fi
  echo "$count commits ok"
}

case "${1:-}" in
  --message)
    [ $# = 2 ] || usage
    check_file "$2"
    ;;
  *..*)
    [ $# = 1 ] || usage
    check_range "$1"
    ;;
  *) usage ;;
esac
