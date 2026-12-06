#!/system/bin/sh
MODDIR="${0%/*}"
DATA_DIR="/data/adb/ds-console"
BIN="$MODDIR/bin/ds-console"
PID_FILE="$DATA_DIR/ds-console.pid"
LOG_FILE="$DATA_DIR/daemon.log"

mkdir -p "$DATA_DIR"

# Wait until boot completes and Droidspaces binary is accessible
TRIES=0
while [ "$(getprop sys.boot_completed)" != "1" ] && [ "$TRIES" -lt 60 ]; do
  sleep 2
  TRIES=$((TRIES + 1))
done

if [ -f "$PID_FILE" ]; then
  OLD_PID="$(cat "$PID_FILE" 2>/dev/null)"
  if [ -n "$OLD_PID" ] && kill -0 "$OLD_PID" 2>/dev/null; then
    exit 0
  fi
fi

chmod 0755 "$BIN" 2>/dev/null
nohup "$BIN" --data-dir "$DATA_DIR" >> "$LOG_FILE" 2>&1 &
echo $! > "$PID_FILE"
