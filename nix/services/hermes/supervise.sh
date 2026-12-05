# neo-hermes-supervise system|docker|restart (supervise.nix sets the env).
kind=${1:-}
case "$kind" in
  restart)
    marker=$RESTART_MARKER
    unit=neo-auto-update-verify.service
    prompt_file=$RESTART_PROMPT
    ;;
  system)
    marker=$SYSTEM_MARKER
    unit=neo-auto-update.service
    prompt_file=$SYSTEM_PROMPT
    ;;
  docker)
    marker=$DOCKER_MARKER
    unit=neo-docker-updater.service
    prompt_file=$DOCKER_PROMPT
    ;;
  *)
    echo "usage: neo-hermes-supervise system|docker|restart" >&2
    exit 2
    ;;
esac

# restart: once per update run, after the boot that restart-check verified.
if [ "$kind" = restart ]; then
  if [ ! -f "$marker" ]; then
    echo "no restart check at $marker: skip Hermes"
    exit 0
  fi
  key=$(jq -r '"\(.run_id) \(.restart_check.boot_id // "")"' "$marker")
  done_file="$HOME/.neo-supervise-restart-done"
  if [ "$(cat "$done_file" 2>/dev/null || true)" = "$key" ]; then
    echo "restart check $key already supervised: skip Hermes"
    exit 0
  fi
fi

changed=false
failed=false
in_progress=false
if [ -f "$marker" ]; then
  changed=$(jq -r '.changed // false' "$marker")
  failed=$(jq -r '.failed // false' "$marker")
  in_progress=$(jq -r '.in_progress // false' "$marker")
  echo "marker $marker changed=$changed failed=$failed in_progress=$in_progress"
  jq . "$marker" || true
else
  echo "no marker at $marker"
fi

unit_failed=false
if systemctl is-failed --quiet "$unit" 2>/dev/null; then
  unit_failed=true
  echo "$unit is failed"
fi

# The updater restarts the server in a minute: supervise the run after
# the restart (neo-hermes-supervise-after-restart), when it can be judged.
if [ "$kind" = system ] && [ "$failed" != true ] && [ "$in_progress" != true ] &&
  [ "$(jq -r '.reboot_scheduled // false' "$marker" 2>/dev/null)" = true ]; then
  echo "restart scheduled: Hermes checks this run after the restart"
  exit 0
fi

if [ "$kind" != restart ] && [ "$changed" != true ] && [ "$failed" != true ] && [ "$in_progress" != true ] && [ "$unit_failed" != true ]; then
  echo "noop: skip Hermes"
  exit 0
fi

# OnSuccess often fires while hermes-agent is still coming back from switch.
# Wait here (after noop) so clean timer ticks stay fast.
echo "Waiting for hermes-agent before supervise ($kind)"
waited=0
while ! systemctl is-active --quiet hermes-agent.service 2>/dev/null; do
  if [ "$waited" -ge 120 ]; then
    echo "hermes-agent still not active after ${waited}s; continuing" >&2
    break
  fi
  sleep 2
  waited=$((waited + 2))
done
# Settle so the model/provider path can come up after the unit is active.
sleep 5

echo "Launching Hermes supervisor for $kind"
hermes --yolo chat -Q --source tool --max-turns 40 \
  -s neo-update-supervisor --query-file "$prompt_file"
if [ "$kind" = restart ]; then
  echo "$key" >"$done_file"
fi
