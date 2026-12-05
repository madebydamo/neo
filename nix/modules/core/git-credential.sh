# git credential helper: the token of the host git asks for, from NEO_GIT_TOKEN_DIR/<host>.
[ "${1:-}" = get ] || exit 0
host=""
while IFS='=' read -r key value; do
  [ -n "$key" ] || break
  if [ "$key" = host ]; then host=$value; fi
done
case "$host" in "" | */* | .*) exit 0 ;; esac
token_file=$NEO_GIT_TOKEN_DIR/$host
[ -r "$token_file" ] || exit 0
echo username=x-access-token
echo "password=$(cat "$token_file")"
