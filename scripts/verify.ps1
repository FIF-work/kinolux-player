param(
    [switch]$CopyToDist,
    [switch]$SkipFmt,
    [switch]$SkipTests,
    [switch]$SkipRelease
)
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot

# Locate cargo: prefer $env:KINOLUX_CARGO / $env:CARGO_HOME / PATH / ~/.cargo/bin.
$cargo = $null
$candidates = @()
if ($env:KINOLUX_CARGO) { $candidates += $env:KINOLUX_CARGO }
if ($env:CARGO_HOME) { $candidates += (Join-Path $env:CARGO_HOME "bin\cargo.exe") }
$pathCmd = Get-Command cargo -ErrorAction SilentlyContinue
if ($pathCmd) { $candidates += $pathCmd.Source }
$candidates += (Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe")

foreach ($c in $candidates) {
    if ($c -and (Test-Path -LiteralPath $c)) {
        $cargo = $c
        break
    }
}
if (-not $cargo) {
    Write-Error "cargo not found. Set KINOLUX_CARGO or install Rust via rustup (https://rustup.rs)."
    exit 1
}

Write-Host "Using cargo: $cargo" -ForegroundColor Cyan
if ($env:CARGO_TARGET_DIR) {
    Write-Host "Using CARGO_TARGET_DIR: $env:CARGO_TARGET_DIR" -ForegroundColor Cyan
}

Push-Location -LiteralPath $root
try {
    if (-not $SkipFmt) {
        Write-Host "`n==> cargo fmt --check" -ForegroundColor Cyan
        & $cargo fmt --check
        if ($LASTEXITCODE -ne 0) {
            throw "cargo fmt --check failed (exit code $LASTEXITCODE)"
        }
    }

    Write-Host "`n==> cargo check --all-targets" -ForegroundColor Cyan
    & $cargo check --all-targets
    if ($LASTEXITCODE -ne 0) {
        throw "cargo check --all-targets failed (exit code $LASTEXITCODE)"
    }

    if (-not $SkipTests) {
        Write-Host "`n==> cargo test" -ForegroundColor Cyan
        & $cargo test
        if ($LASTEXITCODE -ne 0) {
            throw "cargo test failed (exit code $LASTEXITCODE)"
        }
    }

    Write-Host "`n==> Check GLSL shaders" -ForegroundColor Cyan
    $shaderDir = Join-Path $root "runtime\shaders"
    if (-not (Test-Path -LiteralPath $shaderDir)) {
        throw "Missing runtime\shaders directory: $shaderDir"
    }
    $shaders = @(Get-ChildItem -LiteralPath $shaderDir -Filter "*.glsl" -File)
    if ($shaders.Count -eq 0) {
        throw "No .glsl shaders found in runtime\shaders"
    }
    Write-Host "Found $($shaders.Count) shaders: $($shaders.Name -join ', ')"

    if (-not $SkipRelease) {
        Write-Host "`n==> cargo build --release" -ForegroundColor Cyan
        & $cargo build --release
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release failed (exit code $LASTEXITCODE)"
        }

        if ($CopyToDist) {
            $baseTarget = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
            $exeSrc = Join-Path $baseTarget "release\kinolux-player.exe"
            $distDir = Join-Path $root "dist"
            New-Item -ItemType Directory -Force -Path $distDir | Out-Null
            Copy-Item -LiteralPath $exeSrc -Destination (Join-Path $distDir "kinolux-player.exe") -Force
            $distShaders = Join-Path $distDir "shaders"
            New-Item -ItemType Directory -Force -Path $distShaders | Out-Null
            Copy-Item -Path (Join-Path $shaderDir "*.glsl") -Destination $distShaders -Force
            Write-Host "Synced kinolux-player.exe and shaders/ to $distDir" -ForegroundColor Green
        }
    }

    Write-Host "`nAll checks passed!" -ForegroundColor Green
} finally {
    Pop-Location
}
