#!/usr/bin/env bash
set -euo pipefail

system=x86_64-linux

if [ "${1:-}" = evaluate ]; then
  nix eval --json ".#checks.$system" --apply 'builtins.mapAttrs (_: c: c.drvPath)' >/dev/null
  exec nix flake check --no-build
fi

names=$(nix eval --raw ".#checks.$system" --apply 'c: builtins.concatStringsSep "\n" (builtins.attrNames c)')

case "${1:-}" in
  rust) selected=$(grep '^cli-' <<<"$names") ;;
  [1-9]/[1-9])
    selected=$(grep -v '^cli-' <<<"$names" | awk -v i="${1%/*}" -v n="${1#*/}" 'NR % n == i % n')
    ;;
  *)
    echo "usage: checks.sh evaluate | rust | <part>/<parts>" >&2
    exit 2
    ;;
esac

mapfile -t checks <<<"$selected"
printf '%s\n' "${checks[@]}"
nix build --no-link --keep-going --print-build-logs "${checks[@]/#/.#checks.$system.}"
