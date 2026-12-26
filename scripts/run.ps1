param(
    [string]$MediaPath = "",
    [switch]$Debug,
    [switch]$Release
)
$ErrorActionPreference = "Stop"

if ($Debug -and $Release) {
    Write-Error "不能同时指定 -Debug 与 -Release"
    exit 1
}

$root = Split-Path -Parent $PSScriptRoot
$releaseExe = Join-Path $root "target\release\kinolux-player.exe"
$debugExe = Join-Path $root "target\debug\kinolux-player.exe"

if ($Debug) {
    $exe = $debugExe
} elseif ($Release) {
    $exe = $releaseExe
} else {
    $exe = if (Test-Path -LiteralPath $releaseExe) { $releaseExe } else { $debugExe }
}

if (-not (Test-Path -LiteralPath $exe)) {
    $hint = if ($Debug) { "cargo build" } else { "cargo build --release" }
    Write-Error "尚未找到可执行文件：$exe，请先执行 $hint"
    exit 1
}

$runtimeDir = Join-Path $root "runtime"
if (-not (Test-Path -LiteralPath $runtimeDir)) {
    Write-Warning "未找到 runtime 目录：$runtimeDir（可能缺少 libmpv-2.dll / ffmpeg.exe / shaders）"
} else {
    $env:PATH = $runtimeDir + ";" + $env:PATH
}

if (-not [string]::IsNullOrWhiteSpace($MediaPath)) {
    $resolved = Resolve-Path -LiteralPath $MediaPath -ErrorAction SilentlyContinue
    if ($resolved) {
        $argPath = $resolved.Path
    } else {
        # Preserve URLs (http://, rtsp://, etc.) or non-existent paths passed explicitly.
        $argPath = $MediaPath
    }
    Start-Process -FilePath $exe -ArgumentList "`"$argPath`"" -WorkingDirectory $root
} else {
    Start-Process -FilePath $exe -WorkingDirectory $root
}
