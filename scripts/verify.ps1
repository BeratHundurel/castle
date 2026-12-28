[CmdletBinding()]
param(
    [ValidateSet("Fast", "Mcp", "NonUi", "Workspace", "Package", "Tests", "Performance")]
    [string]$Lane = "Fast",
    [string]$Package,
    [string]$TestFilter,
    [string]$TestTarget,
    [switch]$IncludeIgnored,
    [switch]$Doc
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path

if ($Lane -in @("Package", "Tests", "Performance") -and [string]::IsNullOrWhiteSpace($Package))
{
    throw "The $Lane lane requires -Package with a Cargo package name."
}
if ($Lane -notin @("Package", "Tests", "Performance") -and -not [string]::IsNullOrWhiteSpace($Package))
{
    throw "-Package can only be used with the Package, Tests or Performance lane."
}
if ($Lane -eq "Performance" -and [string]::IsNullOrWhiteSpace($TestFilter))
{
    throw "The Performance lane requires -TestFilter with one exact Rust test name."
}
if ($Lane -notin @("Tests", "Performance") -and (-not [string]::IsNullOrWhiteSpace($TestFilter) -or -not [string]::IsNullOrWhiteSpace($TestTarget)))
{
    throw "-TestFilter and -TestTarget can only be used with the Tests or Performance lane."
}
if ($Lane -ne "Performance" -and $IncludeIgnored)
{
    throw "-IncludeIgnored can only be used with the Performance lane."
}
if ($Lane -ne "Tests" -and $Doc)
{
    throw "-Doc can only be used with the Tests lane."
}

$packages = @($Package -split '\s+' | Where-Object { $_ })
if ($Lane -eq "Performance" -and $packages.Count -ne 1)
{
    throw "The Performance lane requires exactly one package."
}
$packageArguments = @($packages | ForEach-Object { "--package"; $_ })
$testTargetArguments = @()
if ([string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR))
{
    $testTargetArguments = @("--target-dir", (Join-Path $repoRoot "target/agent-tests"))
}

$script:VerificationResults = [System.Collections.Generic.List[object]]::new()

function Add-VerificationResult
{
    param(
        [Parameter(Mandatory)]
        [string]$Command,
        [Parameter(Mandatory)]
        [int]$ExitCode
    )

    $script:VerificationResults.Add([pscustomobject]@{
        Command = $Command
        ExitCode = $ExitCode
    })
}

function Invoke-CheckedCommand
{
    param(
        [Parameter(Mandatory)]
        [string]$Executable,
        [Parameter(Mandatory)]
        [string[]]$Arguments
    )

    $command = "$Executable $($Arguments -join ' ')"
    Write-Host ("> {0}" -f $command)
    $exitCode = 1
    try
    {
        & $Executable @Arguments
        $exitCode = $LASTEXITCODE
    } catch
    {
        Write-Host ("Command invocation failed: {0}" -f $_.Exception.Message)
    }

    Add-VerificationResult -Command $command -ExitCode $exitCode
}

function Invoke-CheckedScript
{
    param(
        [Parameter(Mandatory)]
        [string]$Path,
        [string[]]$Arguments = @()
    )

    Invoke-CheckedCommand -Executable "pwsh" -Arguments (
        @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", $Path) + $Arguments
    )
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
        $exitCode = 1
        try
        {
            & cargo @Arguments *> $outputPath
            $exitCode = $LASTEXITCODE
        } catch
        {
            Write-Host ("Command invocation failed: {0}" -f $_.Exception.Message)
        }
        if ($exitCode -ne 0)
        {
            Write-Host ("> cargo {0}" -f ($Arguments -join " "))
            Get-Content -LiteralPath $outputPath
        }
        Add-VerificationResult -Command ("cargo {0}" -f ($Arguments -join " ")) -ExitCode $exitCode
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
            Invoke-CheckedCommand -Executable "cargo" -Arguments (@("fmt") + $packageArguments + @("--", "--check"))
            Invoke-CargoCommand -Arguments (@("clippy") + $packageArguments + @("--all-targets", "--locked", "--", "-D", "warnings"))
            Invoke-CargoCommand -Arguments (@("nextest", "run") + $packageArguments + $testTargetArguments + @("--all-targets", "--locked", "--no-fail-fast"))
            Invoke-QuietCargoCommand -Arguments (@("test", "--quiet") + $packageArguments + $testTargetArguments + @("--doc", "--locked", "--no-fail-fast"))
        }
        "Tests"
        {
            $arguments = @("nextest", "run", "--locked", "--no-fail-fast") + $packageArguments + $testTargetArguments
            if ([string]::IsNullOrWhiteSpace($TestTarget))
            {
                $arguments += "--all-targets"
            } elseif ($TestTarget -eq "lib")
            {
                $arguments += "--lib"
            } else
            {
                $arguments += @("--test", $TestTarget)
            }
            if (-not [string]::IsNullOrWhiteSpace($TestFilter))
            {
                $arguments += @("--", $TestFilter)
            }
            Invoke-CargoCommand -Arguments $arguments
            if ($Doc)
            {
                Invoke-QuietCargoCommand -Arguments (@("test", "--quiet") + $packageArguments + $testTargetArguments + @("--doc", "--locked", "--no-fail-fast"))
            }
        }
        "Fast"
        {
            Invoke-CheckedCommand -Executable "cargo" -Arguments @("fmt", "--all", "--", "--check")
            Invoke-CargoCommand -Arguments @("clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings")
            Invoke-CargoCommand -Arguments (@("nextest", "run", "--locked", "--package", "test_support", "--test", "architecture", "--no-fail-fast") + $testTargetArguments)
        }
        "Mcp"
        {
            Invoke-CargoCommand -Arguments (@("nextest", "run", "--locked", "--package", "castle-mcp", "--all-targets", "--no-fail-fast") + $testTargetArguments)
            Invoke-CheckedScript -Path (Join-Path $PSScriptRoot "mcp/build.ps1")
            Invoke-CheckedScript -Path (Join-Path $PSScriptRoot "mcp/smoke.ps1")
        }
        "NonUi"
        {
            Invoke-CargoCommand -Arguments (@("nextest", "run", "--workspace", "--exclude", "shell", "--exclude", "castle-mcp", "--all-targets", "--locked", "--no-fail-fast") + $testTargetArguments)
            Invoke-QuietCargoCommand -Arguments (@("test", "--quiet", "--workspace", "--exclude", "shell", "--exclude", "castle-mcp", "--doc", "--locked", "--no-fail-fast") + $testTargetArguments)
        }
        "Workspace"
        {
            Write-Host "The Workspace lane includes the acknowledged shell UI baseline test."
            Invoke-CargoCommand -Arguments (@("nextest", "run", "--workspace", "--all-targets", "--locked", "--no-fail-fast") + $testTargetArguments)
            Invoke-QuietCargoCommand -Arguments (@("test", "--quiet", "--workspace", "--doc", "--locked", "--no-fail-fast") + $testTargetArguments)
        }
        "Performance"
        {
            $arguments = @("test", "--package", $Package, "--locked") + $testTargetArguments
            if ([string]::IsNullOrWhiteSpace($TestTarget))
            {
                $arguments += "--lib"
            } else
            {
                $arguments += @("--test", $TestTarget)
            }
            $arguments += @($TestFilter, "--")
            if ($IncludeIgnored)
            {
                $arguments += "--ignored"
            }
            $arguments += @("--exact", "--nocapture", "--test-threads=1")
            Invoke-CargoCommand -Arguments $arguments
        }
    }
} finally
{
    Pop-Location
}

$failures = @($script:VerificationResults | Where-Object { $_.ExitCode -ne 0 })
Write-Host ""
Write-Host "Verification summary for '$Lane':"
foreach ($result in $script:VerificationResults)
{
    $status = if ($result.ExitCode -eq 0) { "PASS" } else { "FAIL (exit $($result.ExitCode))" }
    Write-Host ("  {0}: {1}" -f $status, $result.Command)
}

if ($failures.Count -gt 0)
{
    Write-Host ("Verification lane '{0}' completed with {1} failed check(s)." -f $Lane, $failures.Count)
    exit 1
}

Write-Host "Verification lane '$Lane' passed."
