if [ ! -f "$NEO_CONFIG_XML" ]; then
  echo "syncthing config.xml not written yet"
  exit 1
fi
if grep -q '<insecureAdminAccess>true</insecureAdminAccess>' "$NEO_CONFIG_XML"; then
  echo "insecureAdminAccess already true"
else
  sed -i '/<insecureAdminAccess>/d' "$NEO_CONFIG_XML" || true
  sed -i '/^[[:space:]]*<\/gui>/i\        <insecureAdminAccess>true</insecureAdminAccess>' "$NEO_CONFIG_XML"
  echo "insecureAdminAccess set to true"
fi
chown "$NEO_OWNER" "$NEO_CONFIG_XML" || true
