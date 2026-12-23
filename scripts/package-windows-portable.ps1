[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$SourceExe,
    [Parameter(Mandatory)][string]$SourceMcpExe,
    [Parameter(Mandatory)][ValidateSet('x64', 'arm64')][string]$Architecture,
    [Parameter(Mandatory)][string]$Destination
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem

$app = (Resolve-Path -LiteralPath $SourceExe).Path
$mcp = (Resolve-Path -LiteralPath $SourceMcpExe).Path
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$dist = New-Item -ItemType Directory -Force -Path $Destination
$staging = Join-Path ([System.IO.Path]::GetTempPath()) ("castle-package-" + [guid]::NewGuid().ToString('N'))

try {
    $portable = New-Item -ItemType Directory -Path (Join-Path $staging 'portable') -Force
    $helper = New-Item -ItemType Directory -Path (Join-Path $staging 'mcp') -Force
    Copy-Item -LiteralPath $app -Destination (Join-Path $portable.FullName 'castle.exe')
    Copy-Item -LiteralPath $mcp -Destination (Join-Path $portable.FullName 'castle-mcp.exe')
    Copy-Item -LiteralPath $mcp -Destination (Join-Path $helper.FullName 'castle-mcp.exe')
    foreach ($directory in @($portable, $helper)) {
        Copy-Item -LiteralPath (Join-Path $repoRoot 'LICENSE') -Destination $directory.FullName
        Copy-Item -LiteralPath (Join-Path $repoRoot 'packaging/windows/README.txt') -Destination $directory.FullName
    }
    $archives = @(
        @{ Directory = $portable.FullName; Name = "castle-windows-$Architecture.zip" },
        @{ Directory = $helper.FullName; Name = "castle-mcp-windows-$Architecture.zip" }
    )
    foreach ($archive in $archives) {
        $output = Join-Path $dist.FullName $archive.Name
        if (Test-Path -LiteralPath $output) { Remove-Item -LiteralPath $output }
        [System.IO.Compression.ZipFile]::CreateFromDirectory($archive.Directory, $output)
    }
} finally {
    $resolvedStaging = [System.IO.Path]::GetFullPath($staging)
    $tempRoot = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath()).TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
    if (-not $resolvedStaging.StartsWith($tempRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw 'Packaging staging directory is outside the temporary directory.'
    }
    if (Test-Path -LiteralPath $resolvedStaging) { Remove-Item -LiteralPath $resolvedStaging -Recurse -Force }
}
