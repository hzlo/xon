$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    Write-Host "Running workspace tests..." -ForegroundColor Cyan
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "Building release binaries (xon + xon-mcp)..." -ForegroundColor Cyan
    cargo build --release -p xon-app -p xon-mcp
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $outDir = Join-Path $root "dist\xon-portable"
    $zipPath = Join-Path $root "dist\xon-portable-windows-x64.zip"
    if (Test-Path $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
    New-Item -ItemType Directory -Path $outDir -Force | Out-Null

    Copy-Item -LiteralPath (Join-Path $root "target\release\xon.exe") -Destination (Join-Path $outDir "xon.exe") -Force
    Copy-Item -LiteralPath (Join-Path $root "target\release\xon-mcp.exe") -Destination (Join-Path $outDir "xon-mcp.exe") -Force

    if (Test-Path $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
    Compress-Archive -Path (Join-Path $outDir "*") -DestinationPath $zipPath -Force

    Write-Host "Done:" -ForegroundColor Green
    Write-Host "  Folder: $outDir"
    Write-Host "  Zip:    $zipPath"
} finally {
    Pop-Location
}
