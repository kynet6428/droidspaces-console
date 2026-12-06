param(
    [switch]$SkipCoreBuild,
    [switch]$Install
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$AndroidAppDir = Join-Path $RepoRoot "android-app"
$DistDir = Join-Path $RepoRoot "dist"
$CoreBin = Join-Path $DistDir "ds-console-arm64"
$BuildDir = Join-Path $env:LOCALAPPDATA "ds-console-target\apk-build"

if (-not $SkipCoreBuild) {
    Write-Host "==> 0/5 Building embedded frontend + Rust arm64 core engine..." -ForegroundColor Cyan
    & powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "build-android.ps1")
    if ($LASTEXITCODE -ne 0) { throw "Core build failed" }
}

if (-not (Test-Path $CoreBin)) {
    throw "Embedded core binary not found at $CoreBin"
}

# Locate Android SDK, build-tools, platform jar, and JDK
$SdkDir = if ($env:ANDROID_HOME -and (Test-Path $env:ANDROID_HOME)) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA "Android\Sdk" }
$BuildToolsDir = Get-ChildItem (Join-Path $SdkDir "build-tools") -Directory | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
$PlatformJar = Get-ChildItem (Join-Path $SdkDir "platforms") -Directory | Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName "android.jar" } | Where-Object { Test-Path $_ } | Select-Object -First 1

$JdkBin = $null
if ($env:JAVA_HOME -and (Test-Path (Join-Path $env:JAVA_HOME "bin\javac.exe"))) {
    $JdkBin = Join-Path $env:JAVA_HOME "bin"
} else {
    $jdkFound = Get-ChildItem (Join-Path $env:LOCALAPPDATA "Android") -Recurse -Depth 3 -Filter "javac.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($jdkFound) { $JdkBin = Split-Path $jdkFound.FullName }
}
if (-not $JdkBin) { throw "JDK (javac.exe) not found. Set JAVA_HOME." }

$env:JAVA_HOME = Split-Path $JdkBin
$env:PATH = "$JdkBin;$env:PATH"

$Aapt2 = Join-Path $BuildToolsDir "aapt2.exe"
$D8 = Join-Path $BuildToolsDir "d8.bat"
$ZipAlign = Join-Path $BuildToolsDir "zipalign.exe"
$ApkSigner = Join-Path $BuildToolsDir "apksigner.bat"
$Javac = Join-Path $JdkBin "javac.exe"
$Keytool = Join-Path $JdkBin "keytool.exe"

Write-Host "    SDK Build-Tools : $BuildToolsDir"
Write-Host "    Platform JAR    : $PlatformJar"
Write-Host "    JDK             : $JdkBin"

if (Test-Path $BuildDir) { Remove-Item $BuildDir -Recurse -Force }
$ResFlatDir = Join-Path $BuildDir "res-flat"
$GenSrcDir = Join-Path $BuildDir "gen"
$ClassesDir = Join-Path $BuildDir "classes"
$DexDir = Join-Path $BuildDir "dex"
New-Item -ItemType Directory -Force -Path $ResFlatDir, $GenSrcDir, $ClassesDir, $DexDir, $DistDir | Out-Null

# Copy manifest & res into ASCII build dir so aapt2 never hits non-ASCII path issues
$StageManifest = Join-Path $BuildDir "AndroidManifest.xml"
$StageRes = Join-Path $BuildDir "res"
$StageSrc = Join-Path $BuildDir "src"
Copy-Item (Join-Path $AndroidAppDir "AndroidManifest.xml") $StageManifest -Force
Copy-Item (Join-Path $AndroidAppDir "res") $StageRes -Recurse -Force
Copy-Item (Join-Path $AndroidAppDir "src") $StageSrc -Recurse -Force

Write-Host "==> 1/5 Compiling Android resources (aapt2)..." -ForegroundColor Cyan
$ResZip = Join-Path $BuildDir "res.zip"
& $Aapt2 compile --dir $StageRes -o $ResZip
if ($LASTEXITCODE -ne 0) { throw "aapt2 compile failed" }

$BaseApk = Join-Path $BuildDir "base.apk"
& $Aapt2 link $ResZip -I $PlatformJar --manifest $StageManifest --java $GenSrcDir -o $BaseApk --auto-add-overlay
if ($LASTEXITCODE -ne 0) { throw "aapt2 link failed" }

Write-Host "==> 2/5 Compiling Java sources (javac)..." -ForegroundColor Cyan
$JavaFiles = @(Get-ChildItem $StageSrc, $GenSrcDir -Recurse -Filter "*.java" | Select-Object -ExpandProperty FullName)
& $Javac --release 11 -encoding UTF-8 -classpath $PlatformJar -d $ClassesDir @JavaFiles
if ($LASTEXITCODE -ne 0) { throw "javac failed" }

Write-Host "==> 3/5 Converting bytecode to DEX (d8)..." -ForegroundColor Cyan
$ClassFiles = @(Get-ChildItem $ClassesDir -Recurse -Filter "*.class" | Select-Object -ExpandProperty FullName)
$QuotedClasses = ($ClassFiles | ForEach-Object { '"' + $_ + '"' }) -join ' '
& cmd /c "`"$D8`" --min-api 29 --lib `"$PlatformJar`" --output `"$DexDir`" $QuotedClasses"
if ($LASTEXITCODE -ne 0) { throw "d8 failed" }

Write-Host "==> 4/5 Packaging classes.dex & embedded arm64 engine into APK..." -ForegroundColor Cyan
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::Open($BaseApk, [System.IO.Compression.ZipArchiveMode]::Update)
try {
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
        $zip, (Join-Path $DexDir "classes.dex"), "classes.dex", [System.IO.Compression.CompressionLevel]::Optimal
    ) | Out-Null
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
        $zip, $CoreBin, "lib/arm64-v8a/libds_console.so", [System.IO.Compression.CompressionLevel]::Optimal
    ) | Out-Null
} finally {
    $zip.Dispose()
}

$AlignedApk = Join-Path $BuildDir "aligned.apk"
& $ZipAlign -f -p 4 $BaseApk $AlignedApk
if ($LASTEXITCODE -ne 0) { throw "zipalign failed" }

Write-Host "==> 5/5 Signing APK (v2/v3 apksigner)..." -ForegroundColor Cyan
$KeystorePath = Join-Path $env:LOCALAPPDATA "ds-console-target\ds-console-debug.jks"
if (-not (Test-Path $KeystorePath)) {
    & $Keytool -genkeypair -v -keystore $KeystorePath -storepass android -keypass android `
        -alias dsconsole -keyalg RSA -keysize 2048 -validity 10000 `
        -dname "CN=Droidspaces Console,O=Droidspaces,C=CN"
    if ($LASTEXITCODE -ne 0) { throw "keytool failed" }
}

$SignedApkTemp = Join-Path $BuildDir "ds-console-signed.apk"
& cmd /c "`"$ApkSigner`" sign --ks `"$KeystorePath`" --ks-pass pass:android --key-pass pass:android --ks-key-alias dsconsole --out `"$SignedApkTemp`" `"$AlignedApk`""
if ($LASTEXITCODE -ne 0) { throw "apksigner failed" }

$FinalApk = Join-Path $DistDir "ds-console.apk"
Copy-Item $SignedApkTemp $FinalApk -Force
Write-Host "==> APK built & signed: $FinalApk ($([math]::Round((Get-Item $FinalApk).Length / 1MB, 2)) MB)" -ForegroundColor Green

if ($Install) {
    Write-Host "==> Installing APK to connected Android device via ADB..." -ForegroundColor Cyan
    & adb install -r $FinalApk
    if ($LASTEXITCODE -ne 0) { throw "adb install failed" }
    Write-Host "==> Installed! Launching DS Console on phone..." -ForegroundColor Green
    & adb shell am start -n com.droidspaces.console/.MainActivity
}
