[CmdletBinding()]
param(
    [switch]$SkipWorkspaceCheck
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path

function Invoke-CheckedCommand {
    param(
        [Parameter(Mandatory)]
        [string]$Executable,
        [Parameter(Mandatory)]
        [string[]]$Arguments
    )

    Write-Host ("> {0} {1}" -f $Executable, ($Arguments -join " "))
    & $Executable @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Command failed with exit code ${LASTEXITCODE}: $Executable"
    }
}

Push-Location $repoRoot
try {
    foreach ($tool in @("cargo", "rustc", "pwsh")) {
        if ($null -eq (Get-Command $tool -ErrorAction SilentlyContinue)) {
            throw "Required tool '$tool' was not found on PATH."
        }
    }

    if (-not $SkipWorkspaceCheck) {
        Invoke-CheckedCommand -Executable "cargo" -Arguments @("check", "--workspace", "--locked")
    }

    Write-Host "Development tools are available. MCP builds and tests are opt-in."
    Write-Host "For iteration: make test-package PACKAGE=<affected-package> TEST=<filter>"
}
finally {
    Pop-Location
}
