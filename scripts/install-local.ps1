#requires -Version 5.1

[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$destination = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\BoardRevisionAgent'

Push-Location -LiteralPath $root
try {
    cargo build --locked --bins
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo failed with exit code $LASTEXITCODE"
    }
    New-Item -ItemType Directory -Path $destination -Force | Out-Null
    foreach ($name in 'board-revision.exe', 'board-revision-gui.exe') {
        Copy-Item -LiteralPath (Join-Path $root "target\debug\$name") -Destination (Join-Path $destination $name) -Force
    }
    Get-ChildItem -LiteralPath $destination -Filter 'board-revision*.exe' | Select-Object -ExpandProperty FullName
} finally {
    Pop-Location
}
