#requires -Version 7.0
[CmdletBinding()]
param([ValidateSet('debug', 'release')][string]$Profile = 'debug')

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$arguments = @('build', '--locked', '--package', 'castle-mcp', '--bin', 'castle-mcp', '--message-format=json')
if ($Profile -eq 'release') { $arguments += '--release' }
$executable = $null
Push-Location $repoRoot
try {
    & cargo @arguments | ForEach-Object {
        $message = $_ | ConvertFrom-Json
        if ($message.reason -eq 'compiler-artifact' -and $message.target.name -eq 'castle-mcp' -and $message.executable) {
            $executable = $message.executable
        }
        if ($message.reason -eq 'compiler-message' -and $message.message.rendered) {
            [Console]::Error.WriteLine($message.message.rendered)
        }
    }
    if ($LASTEXITCODE -ne 0 -or -not $executable -or -not (Test-Path -LiteralPath $executable -PathType Leaf)) {
        throw 'Cargo did not produce the Castle MCP executable.'
    }
    $directory = New-Item -ItemType Directory -Force -Path (Join-Path $repoRoot ".agent-data/mcp-server/$Profile")
    Copy-Item -LiteralPath $executable -Destination (Join-Path $directory.FullName 'castle-mcp.exe')
    Write-Host "MCP build ready: $executable"
    Write-Host "Agent launcher copy: $($directory.FullName)"
} finally { Pop-Location }
