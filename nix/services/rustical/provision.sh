if [ -z "$NEO_PRINCIPALS" ]; then
  echo "rustical SSO is off (no ssoPassword, tinyauth or users): nothing to provision"
  exit 0
fi

rustical() { docker exec -i rustical /usr/local/bin/rustical "$@"; }

rustical health >/dev/null
readarray -t ids <<<"$NEO_PRINCIPALS"
for id in "${ids[@]}"; do
  rustical principals create "$id" || true
  rustical principals edit "$id" --password <"$NEO_PASSWORD_FILE"
done
