#!/system/bin/sh
MODDIR="${0%/*}"
DATA_DIR="/data/adb/ds-console"
BIN="$MODDIR/bin/ds-console"
PID_FILE="$DATA_DIR/ds-console.pid"
LOG_FILE="$DATA_DIR/daemon.log"

echo "========================================="
echo " Droidspaces Console (ds-console)"
echo "========================================="

RUNNING=0
if [ -f "$PID_FILE" ]; then
  PID="$(cat "$PID_FILE" 2>/dev/null)"
  if [ -n "$PID" ] && kill -0 "$PID" 2>/dev/null; then
    RUNNING=1
    echo "Status   : RUNNING (PID $PID)"
  fi
fi

if [ "$RUNNING" -eq 0 ]; then
  echo "Status   : STOPPED -> Starting daemon..."
  mkdir -p "$DATA_DIR"
  chmod 0755 "$BIN" 2>/dev/null
  nohup "$BIN" --data-dir "$DATA_DIR" >> "$LOG_FILE" 2>&1 &
  echo $! > "$PID_FILE"
  sleep 1
  echo "Started  : PID $(cat "$PID_FILE")"
fi

PORT=7681
if [ -f "$DATA_DIR/config.json" ]; then
  PARSED_PORT="$(grep -o '"port":[[:space:]]*[0-9]*' "$DATA_DIR/config.json" | grep -o '[0-9]*' | head -n 1)"
  if [ -n "$PARSED_PORT" ]; then
    PORT="$PARSED_PORT"
  fi
fi

echo "Local URL: http://127.0.0.1:$PORT"
ip -4 -o addr show scope global 2>/dev/null | awk -v p="$PORT" '$2 !~ /^(ds-|docker|veth)/ {split($4,a,"/"); if (a[1] !~ /^172\.28\./) printf "LAN URL  : http://%s:%s (%s)\n", a[1], p, $2}'

if [ -f "$DATA_DIR/initial_password.txt" ]; then
  echo "Init Pass: $(cat "$DATA_DIR/initial_password.txt")"
else
  echo "Password : Custom password set in $DATA_DIR/config.json"
fi
echo "Log file : $LOG_FILE"
