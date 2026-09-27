[CmdletBinding()]
param(
    [ValidateSet("Fast", "Mcp", "McpLauncher", "NonUi", "Workspace", "Package")]
    [string]$Lane = "Fast",
    [string]$Package
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path

if ($Lane -eq "Package" -and [string]::IsNullOrWhiteSpace($Package))
{
    throw "The Package lane requires -Package with a Cargo package name."
}
if ($Lane -ne "Package" -and -not [string]::IsNullOrWhiteSpace($Package))
{
    throw "-Package can only be used with the Package lane."
}

function Invoke-CheckedCommand
{
    param(
        [Parameter(Mandatory)]
        [string]$Executable,
        [Parameter(Mandatory)]
        [string[]]$Arguments
    )

    Write-Host ("> {0} {1}" -f $Executable, ($Arguments -join " "))
    & $Executable @Arguments
    if ($LASTEXITCODE -ne 0)
    {
        throw "Command failed with exit code ${LASTEXITCODE}: $Executable"
    }
}

$requiredTools = @("cargo")
if ($Lane -ne "McpLauncher")
{
    $requiredTools += "cargo-nextest"
}

foreach ($tool in $requiredTools)
{
    if ($null -eq (Get-Command $tool -ErrorAction SilentlyContinue))
    {
        throw "Required tool '$tool' was not found on PATH. See AGENTS.md for installation instructions."
    }
}

function Invoke-CargoCommand
{
    param([string[]]$Arguments)

    Invoke-CheckedCommand -Executable "cargo" -Arguments $Arguments
}

function Invoke-QuietCargoCommand
{
    param([string[]]$Arguments)

    $outputPath = [System.IO.Path]::GetTempFileName()
    try
    {
        & cargo @Arguments *> $outputPath
        $exitCode = $LASTEXITCODE
        if ($exitCode -ne 0)
        {
            Write-Host ("> cargo {0}" -f ($Arguments -join " "))
            Get-Content -LiteralPath $outputPath
            throw "Command failed with exit code ${exitCode}: cargo"
        }
    } finally
    {
        Remove-Item -LiteralPath $outputPath -Force -ErrorAction SilentlyContinue
    }
}

Push-Location $repoRoot
try
{
    switch ($Lane)
    {
        "Package"
        {
            Invoke-CheckedCommand -Executable "cargo" -Arguments @("fmt", "--package", $Package, "--", "--check")
            Invoke-CargoCommand -Arguments @("clippy", "--package", $Package, "--all-targets", "--locked", "--", "-D", "warnings")
            Invoke-CargoCommand -Arguments @("nextest", "run", "--package", $Package, "--all-targets", "--locked", "--no-fail-fast")
            Invoke-QuietCargoCommand -Arguments @("test", "--quiet", "--package", $Package, "--doc", "--locked", "--no-fail-fast")
        }
        "Fast"
        {
            Invoke-CheckedCommand -Executable "cargo" -Arguments @("fmt", "--all", "--", "--check")
            Invoke-CargoCommand -Arguments @("clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings")
            Invoke-CargoCommand -Arguments @("nextest", "run", "--locked", "--package", "storage", "--test", "architecture", "--no-fail-fast")
        }
        "Mcp"
        {
            Invoke-CargoCommand -Arguments @("nextest", "run", "--locked", "--package", "castle-mcp", "--all-targets", "--no-fail-fast")
            Invoke-QuietCargoCommand -Arguments @("test", "--quiet", "--locked", "--package", "castle-mcp", "--doc", "--no-fail-fast")
            & (Join-Path $PSScriptRoot "mcp-smoke.ps1") -Launcher Configured
        }
        "McpLauncher"
        {
            & (Join-Path $PSScriptRoot "test-mcp-launcher.ps1")
        }
        "NonUi"
        {
            Invoke-CargoCommand -Arguments @("nextest", "run", "--workspace", "--exclude", "shell", "--all-targets", "--locked", "--no-fail-fast")
            Invoke-QuietCargoCommand -Arguments @("test", "--quiet", "--workspace", "--exclude", "shell", "--doc", "--locked", "--no-fail-fast")
        }
        "Workspace"
        {
            Write-Host "The Workspace lane includes the acknowledged shell UI baseline test."
            Invoke-CargoCommand -Arguments @("nextest", "run", "--workspace", "--all-targets", "--locked", "--no-fail-fast")
            Invoke-QuietCargoCommand -Arguments @("test", "--quiet", "--workspace", "--doc", "--locked", "--no-fail-fast")
        }
    }

    Write-Host "Verification lane '$Lane' passed."
} finally
{
    Pop-Location
}
