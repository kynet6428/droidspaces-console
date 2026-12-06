param(
    [int]$AndroidPlatform = 29,
    [string]$NdkPath = ""
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$FrontendDir = Join-Path $RepoRoot "frontend"
$BackendDir = Join-Path $RepoRoot "backend"
$KsuDir = Join-Path $RepoRoot "ksu-module"
$DistDir = Join-Path $RepoRoot "dist"

# Use an ASCII target directory to avoid MinGW/NDK linker issues on non-ASCII Windows paths
$AsciiTargetDir = Join-Path $env:LOCALAPPDATA "ds-console-target"
New-Item -ItemType Directory -Force -Path $AsciiTargetDir | Out-Null
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null

# Ensure rustc's bundled self-contained MinGW tools (dlltool.exe) are on PATH for host proc-macro builds
$RustSysroot = (& rustc --print sysroot).Trim()
$SelfContainedBin = Join-Path $RustSysroot "lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
if (Test-Path $SelfContainedBin) {
    $env:PATH = "$SelfContainedBin;$env:PATH"
}

Write-Host "==> 1/3 Building React + xterm.js PWA frontend..." -ForegroundColor Cyan
Push-Location $FrontendDir
try {
    & npm.cmd run build
    if ($LASTEXITCODE -ne 0) { throw "Frontend build failed" }
} finally {
    Pop-Location
}

Write-Host "==> 2/3 Cross-compiling Rust daemon for arm64-v8a (aarch64-linux-android)..." -ForegroundColor Cyan
if (-not $NdkPath) {
    if ($env:ANDROID_NDK_HOME -and (Test-Path $env:ANDROID_NDK_HOME)) {
        $NdkPath = $env:ANDROID_NDK_HOME
    } else {
        $ndkParent = Join-Path $env:LOCALAPPDATA "Android\Sdk\ndk"
        if (Test-Path $ndkParent) {
            $latest = Get-ChildItem $ndkParent -Directory | Sort-Object Name -Descending | Select-Object -First 1
            if ($latest) { $NdkPath = $latest.FullName }
        }
    }
}
if (-not $NdkPath -or -not (Test-Path $NdkPath)) {
    throw "Android NDK not found. Pass -NdkPath or set ANDROID_NDK_HOME."
}

$env:ANDROID_NDK_HOME = $NdkPath
$env:CARGO_TARGET_DIR = $AsciiTargetDir

# Reuse NDK's llvm-dlltool.exe for Windows-GNU host proc-macro builds (e.g. rust-embed)
$NdkDlltool = Join-Path $NdkPath "toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-dlltool.exe"
if (Test-Path $NdkDlltool) {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-C dlltool=$NdkDlltool"
}

Write-Host "    ANDROID_NDK_HOME = $NdkPath"
Write-Host "    CARGO_TARGET_DIR = $AsciiTargetDir"

Push-Location $BackendDir
try {
    & cargo ndk -t arm64-v8a --platform $AndroidPlatform build --release --bin ds-console
    if ($LASTEXITCODE -ne 0) { throw "cargo ndk build failed" }
} finally {
    Pop-Location
}

$BuiltBin = Join-Path $AsciiTargetDir "aarch64-linux-android\release\ds-console"
if (-not (Test-Path $BuiltBin)) {
    throw "Expected arm64 binary not found at $BuiltBin"
}

$OutBin = Join-Path $DistDir "ds-console-arm64"
Copy-Item $BuiltBin $OutBin -Force
Write-Host "    Built binary: $OutBin ($([math]::Round((Get-Item $OutBin).Length / 1MB, 2)) MB)" -ForegroundColor Green

Write-Host "==> 3/3 Packaging KernelSU / APatch flashable module zip..." -ForegroundColor Cyan
$StageDir = Join-Path $AsciiTargetDir "ksu-stage"
if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $StageDir "bin") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $StageDir "webroot") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $StageDir "META-INF\com\google\android") | Out-Null

# Copy shell scripts with LF line endings so Android /system/bin/sh executes cleanly
foreach ($name in @("module.prop", "customize.sh", "service.sh", "action.sh")) {
    $content = (Get-Content (Join-Path $KsuDir $name) -Raw) -replace "`r`n", "`n"
    [System.IO.File]::WriteAllText((Join-Path $StageDir $name), $content, (New-Object System.Text.UTF8Encoding($false)))
}
foreach ($meta in @("META-INF\com\google\android\update-binary", "META-INF\com\google\android\updater-script")) {
    $content = (Get-Content (Join-Path $KsuDir $meta) -Raw) -replace "`r`n", "`n"
    [System.IO.File]::WriteAllText((Join-Path $StageDir $meta), $content, (New-Object System.Text.UTF8Encoding($false)))
}
Copy-Item (Join-Path $KsuDir "webroot\index.html") (Join-Path $StageDir "webroot\index.html") -Force
Copy-Item $OutBin (Join-Path $StageDir "bin\ds-console") -Force

$ZipPath = Join-Path $DistDir "ds-console-ksu-module.zip"
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::Open($ZipPath, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    Get-ChildItem $StageDir -Recurse -File | ForEach-Object {
        $rel = $_.FullName.Substring($StageDir.Length + 1).Replace('\', '/')
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip, $_.FullName, $rel, [System.IO.Compression.CompressionLevel]::Optimal
        ) | Out-Null
    }
} finally {
    $zip.Dispose()
}

Write-Host "==> Build complete!" -ForegroundColor Green
Write-Host "    Standalone binary : $OutBin"
Write-Host "    KernelSU module   : $ZipPath"
