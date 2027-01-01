{...}: {
  perSystem = {pkgs, ...}: {
    checks.hermes-supervise =
      pkgs.runCommand "hermes-supervise" {
        nativeBuildInputs = [pkgs.jq pkgs.coreutils pkgs.gnugrep];
      } ''
        set -euo pipefail
        script=${../services/hermes/supervise.sh}
        fails=0
        fail() { echo "FAIL $*" >&2; fails=1; }
        ok() { echo "ok   $*"; }

        mkdir bin
        printf '#!/bin/sh\nexit 0\n' > bin/sleep
        cat > bin/systemctl <<'EOS'
        #!/bin/sh
        [ "$1" = is-active ]
        EOS
        cat > bin/hermes <<'EOS'
        #!/bin/sh
        if [ "$1" = send ]; then
          [ "$2 $3" = "--to telegram" ] || exit 2
          echo "$*" >> sent
          exit "''${SEND_STATUS:-0}"
        fi
        echo chat >> chats
        echo "$REPLY_TEXT" >&2
        exit "$REPLY_STATUS"
        EOS
        chmod +x bin/*
        export PATH=$PWD/bin:$PATH HOME=$PWD NO_CREDITS_STATUS=78
        export SYSTEM_MARKER=$PWD/run.json DOCKER_MARKER=$PWD/run.json RESTART_MARKER=$PWD/run.json
        export SYSTEM_PROMPT=prompt DOCKER_PROMPT=prompt RESTART_PROMPT=prompt

        check() {
          local name=$1 kind=$2 want_status=$3 want_chats=$4 want_sent=$5 status=0
          rm -f sent chats
          touch sent chats
          bash -euo pipefail "$script" "$kind" > log 2>&1 || status=$?
          if [ "$status $(wc -l < chats) $(wc -l < sent)" = "$want_status $want_chats $want_sent" ]; then
            ok "$name"
          else
            fail "$name: status $status, chats $(wc -l < chats), sent $(wc -l < sent)"
            cat log >&2
          fi
        }

        echo '{"changed":true,"failed":false}' > run.json
        export REPLY_STATUS=0 REPLY_TEXT="Billing or credits exhausted: quoted from a log"
        check "a finished review succeeds" system 0 1 0

        export REPLY_STATUS=1 REPLY_TEXT="Connection error."
        check "another error keeps its status for the retry" system 1 1 0

        export REPLY_TEXT="Billing or credits exhausted: HTTP 402"
        check "no credits: one message, no retry" system 78 1 1
        grep -q "the system update" sent || fail "message does not name the system update: $(cat sent)"
        check "no credits after a container update" docker 78 1 1
        grep -q "the container update" sent || fail "message does not name the container update: $(cat sent)"
        SEND_STATUS=1 check "no credits and no message channel" system 78 1 1

        echo '{"run_id":"r1","changed":true,"restart_check":{"boot_id":"b1"}}' > run.json
        check "no credits after a restart" restart 78 1 1
        [ ! -f .neo-supervise-restart-done ] && ok "the restart stays unchecked" || fail "restart marked as checked"

        echo '{"changed":false,"failed":false}' > run.json
        check "nothing changed: Hermes is not asked" system 0 0 0

        [ "$fails" = 0 ] && touch $out
      '';
  };
}
