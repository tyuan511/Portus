# Packages a built Portus.exe into a distributable zip.
#
# Usage: powershell -File scripts/package-windows.ps1 <Portus.exe path> <version> <output directory>
param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$OutputDir
)

$ErrorActionPreference = 'Stop'

if (-not ($Version -match '^[0-9]+\.[0-9]+\.[0-9]+$')) {
    throw "Expected a version in X.Y.Z format, got $Version."
}
if (-not (Test-Path -LiteralPath $Binary -PathType Leaf)) {
    throw "Expected a Windows binary at $Binary."
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$OutputDir = (Resolve-Path $OutputDir).Path

$name = "Portus-v$Version-windows-x86_64.zip"
$staging = Join-Path ([System.IO.Path]::GetTempPath()) ("portus-package-" + [Guid]::NewGuid().ToString('N'))
try {
    New-Item -ItemType Directory -Path $staging | Out-Null
    Copy-Item -LiteralPath $Binary -Destination (Join-Path $staging 'Portus.exe')
    Copy-Item -LiteralPath (Join-Path $repoRoot 'README.md') -Destination (Join-Path $staging 'README.md')

    $zip = Join-Path $staging $name
    Compress-Archive -Path (Join-Path $staging 'Portus.exe'), (Join-Path $staging 'README.md') `
        -DestinationPath $zip -CompressionLevel Optimal

    Move-Item -Force -LiteralPath $zip -Destination (Join-Path $OutputDir $name)
    Write-Output "Created $(Join-Path $OutputDir $name)"
}
finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue -LiteralPath $staging
}
