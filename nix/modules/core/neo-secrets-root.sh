# neo-secrets-root (sudo for neo-web, nix/services/neo/default.nix):
#   decrypt <file.sops.yaml>       decrypted document as JSON on stdout
#   escrow <ssh-ed25519 pub>...    the host key as identity.sops.yaml, encrypted to those keys only
# SOPS_AGE_SSH_PRIVATE_KEY_FILE is the host key (neo.core.secrets.identityFile).
case "${1:-}" in
  decrypt)
    f=${2:?usage: neo-secrets-root decrypt <file.sops.yaml>}
    case "$f" in *.sops.yaml) ;; *) echo "not a .sops.yaml file: $f" >&2; exit 2 ;; esac
    exec sops decrypt --input-type yaml --output-type json "$f"
    ;;
  escrow)
    shift
    [ "$#" -gt 0 ] || { echo "usage: neo-secrets-root escrow <ssh-ed25519 public key>..." >&2; exit 2; }
    recipients=$(IFS=,; echo "$*")
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    chmod 700 "$tmp"
    {
      echo "ssh_host_ed25519_key: |"
      sed 's/^/  /' "$SOPS_AGE_SSH_PRIVATE_KEY_FILE"
      printf 'ssh_host_ed25519_key_pub: "%s"\n' "$(cat "$SOPS_AGE_SSH_PRIVATE_KEY_FILE.pub")"
    } > "$tmp/identity.yaml"
    sops encrypt --age "$recipients" --input-type yaml --output-type yaml "$tmp/identity.yaml"
    ;;
  *)
    echo "usage: neo-secrets-root decrypt <file.sops.yaml> | escrow <ssh-ed25519 public key>..." >&2
    exit 2
    ;;
esac
