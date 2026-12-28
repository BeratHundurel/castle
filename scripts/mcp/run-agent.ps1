#requires -Version 7.0

[CmdletBinding()]
param(
    [string]$Database = ".agent-data/castle.db",
    [ValidateSet("debug", "release")]
    [string]$Profile = "debug"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
$binaryPath = Join-Path $repoRoot ".agent-data/mcp-server/$Profile/castle-mcp.exe"
$runRoot = Join-Path $repoRoot ".agent-data/mcp-runs"
$runDirectory = $null

if ($Database -ne ":memory:" -and -not [System.IO.Path]::IsPathRooted($Database)) {
    $Database = Join-Path $repoRoot $Database
}
if ($Database -ne ":memory:") {
    $Database = [System.IO.Path]::GetFullPath($Database)
    $agentDataRoot = [System.IO.Path]::GetFullPath((Join-Path $repoRoot '.agent-data')).TrimEnd('\') + '\'
    if (-not $Database.StartsWith($agentDataRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw 'The agent launcher only accepts databases under .agent-data. Use the app setup for development data.'
    }
}

# A warm agent session launches immediately. Rebuild explicitly after MCP/shared schema changes.
if (-not (Test-Path -LiteralPath $binaryPath -PathType Leaf)) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'build.ps1') -Profile $Profile | ForEach-Object { [Console]::Error.WriteLine($_) }
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $binaryPath -PathType Leaf)) {
        throw "Castle MCP build failed. Run make mcp-development-build for diagnostics."
    }
}

try {
    New-Item -ItemType Directory -Force -Path $runRoot | Out-Null
    $runDirectory = Join-Path $runRoot ([guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $runDirectory | Out-Null
    $runBinary = Join-Path $runDirectory "castle-mcp.exe"
    Copy-Item -LiteralPath $binaryPath -Destination $runBinary

    & $runBinary --database $Database
    $serverExitCode = $LASTEXITCODE
}
finally {
    if ($null -ne $runDirectory -and (Test-Path -LiteralPath $runDirectory)) {
        $runBinary = Join-Path $runDirectory "castle-mcp.exe"
        if (Test-Path -LiteralPath $runBinary) {
            Remove-Item -LiteralPath $runBinary
        }
        Remove-Item -LiteralPath $runDirectory
    }
}

exit $serverExitCode
