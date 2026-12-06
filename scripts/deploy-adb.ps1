param(
    [int]$Port = 7681,
    [string]$Password = "",
    [switch]$ForwardAdb
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$BinPath = Join-Path $RepoRoot "dist\ds-console-arm64"

if (-not (Test-Path $BinPath)) {
    throw "Binary not found at $BinPath. Run scripts/build-android.ps1 first."
}

Write-Host "==> Pushing ds-console to Android device via ADB..." -ForegroundColor Cyan
& adb push $BinPath /data/local/tmp/ds-console
if ($LASTEXITCODE -ne 0) { throw "adb push failed" }

$PassLine = ""
if ($Password) {
    $EscapedPass = $Password.Replace("'", "'""'""'")
    $PassLine = "--password '$EscapedPass'"
}

$ScriptBody = @'
#!/system/bin/sh
mkdir -p /data/adb/ds-console
if [ -f /data/adb/ds-console/ds-console.pid ]; then
  OLD=$(cat /data/adb/ds-console/ds-console.pid 2>/dev/null)
  if [ -n "$OLD" ]; then
    kill "$OLD" 2>/dev/null || true
    sleep 1
  fi
fi
rm -f /data/adb/ds-console/ds-console
cp /data/local/tmp/ds-console /data/adb/ds-console/ds-console
chmod 0755 /data/adb/ds-console/ds-console
nohup /data/adb/ds-console/ds-console --port __PORT__ --data-dir /data/adb/ds-console __PASS__ > /data/adb/ds-console/daemon.log 2>&1 < /dev/null &
echo $! > /data/adb/ds-console/ds-console.pid
sleep 1
cat /data/adb/ds-console/daemon.log
'@

$ScriptBody = $ScriptBody.Replace("__PORT__", "$Port").Replace("__PASS__", $PassLine) -replace "`r`n", "`n"
$LocalTmpScript = Join-Path $env:TEMP "ds-console-start.sh"
[System.IO.File]::WriteAllText($LocalTmpScript, $ScriptBody, (New-Object System.Text.UTF8Encoding($false)))

& adb push $LocalTmpScript /data/local/tmp/ds-console-start.sh | Out-Null
Remove-Item $LocalTmpScript -Force -ErrorAction SilentlyContinue

Write-Host "==> Starting ds-console as root on device..." -ForegroundColor Cyan
& adb shell "su -c 'sh /data/local/tmp/ds-console-start.sh; rm -f /data/local/tmp/ds-console-start.sh'"

if ($ForwardAdb) {
    & adb forward "tcp:$Port" "tcp:$Port"
    Write-Host "==> ADB port forwarding active: http://127.0.0.1:$Port" -ForegroundColor Green
}
