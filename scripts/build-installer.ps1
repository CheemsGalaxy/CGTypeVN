param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$cargoTomlPath = Join-Path $repoRoot "Cargo.toml"
$issPath = Join-Path $repoRoot "installer\setup.iss"
$distDir = Join-Path $repoRoot "dist"

$cargoContent = Get-Content -Path $cargoTomlPath -Raw -Encoding UTF8
$versionMatch = [regex]::Match($cargoContent, '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    Write-Error "Could not read [workspace.package] version from $cargoTomlPath"
    exit 1
}
$version = $versionMatch.Groups[1].Value

Push-Location $repoRoot
try {
    if (-not $SkipBuild) {
        Write-Host "Building release workspace ($version)..."
        & cargo build --release --workspace
        if ($LASTEXITCODE -ne 0) {
            exit $LASTEXITCODE
        }
    }

    $daemonExe = Join-Path $repoRoot "target\release\cgtypevn.exe"
    $settingsExe = Join-Path $repoRoot "target\release\cgtypevn-settings.exe"
    if (-not (Test-Path $daemonExe) -or -not (Test-Path $settingsExe)) {
        Write-Error "Release binaries not found in target\release. Run cargo build --release --workspace first."
        exit 1
    }

    $isccCmd = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    $isccPath = if ($isccCmd) { $isccCmd.Source } else { $null }
    if (-not $isccPath) {
        $candidates = @(
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        )
        $isccPath = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    }

    if (-not $isccPath) {
        Write-Warning "Inno Setup compiler (ISCC.exe) was not found."
        Write-Host "Install Inno Setup 6 using:"
        Write-Host "  winget install JRSoftware.InnoSetup"
        exit 1
    }

    if (-not (Test-Path $distDir)) {
        New-Item -ItemType Directory -Path $distDir | Out-Null
    }

    Write-Host "Compiling installer with ISCC ($isccPath)..."
    & $isccPath "/DMyAppVersion=$version" $issPath
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }

    $outputExe = Join-Path $distDir "CGTypeVN-$version-Setup.exe"
    if (-not (Test-Path $outputExe)) {
        Write-Error "Expected installer output not found: $outputExe"
        exit 1
    }

    $sizeMb = [math]::Round((Get-Item $outputExe).Length / 1MB, 2)
    Write-Host "Installer created: $outputExe ($sizeMb MB)"
}
finally {
    Pop-Location
}
