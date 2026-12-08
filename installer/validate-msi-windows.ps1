#requires -Version 7.0
<#
.SYNOPSIS
Checks an MSI with the native Windows Installer APIs, then installs and removes it.
.DESCRIPTION
Use -OnlyNativeOpen to inspect both packages without installing anything.
The caller supplies local files; the CI workflow downloads only this repository's
release assets. Wine results are not accepted as native validation.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $CandidatePath,
    [Parameter(Mandatory)] [ValidatePattern('^[0-9A-Fa-f]{64}$')] [string] $CandidateSha256,
    [string] $BaselinePath,
    [string] $LogDirectory = 'artifacts/logs',
    [switch] $OnlyNativeOpen,
    [switch] $RequireReleaseTools
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows) { throw 'This check requires native Windows, not Linux or Wine.' }
New-Item -ItemType Directory -Force -Path $LogDirectory | Out-Null
$logs = (Resolve-Path -LiteralPath $LogDirectory).Path
$executables = @('scientific_suite.exe', 'imc-info.exe', 'imc_convert.exe')
if ($RequireReleaseTools) {
    $executables += @('imc_test.exe', 'imc_finalize.exe', 'imc_studio.exe', 'imc_compare_runs.exe')
}

if (-not ('ScientificSuiteMsiNative' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ScientificSuiteMsiNative {
    [DllImport("msi.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    public static extern uint MsiOpenDatabaseW(string path, IntPtr persist, out uint handle);
    [DllImport("msi.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    public static extern uint MsiOpenPackageExW(string path, uint options, out uint handle);
    [DllImport("msi.dll", ExactSpelling = true)]
    public static extern uint MsiCloseHandle(uint handle);
    [DllImport("msi.dll", ExactSpelling = true)]
    public static extern uint MsiSetInternalUI(uint level, IntPtr window);
}
'@
}

function Get-NativeOpenResult([string] $Path) {
    $resolved = (Resolve-Path -LiteralPath $Path).Path
    [uint32] $databaseHandle = 0
    [uint32] $packageHandle = 0
    try {
        $databaseResult = [ScientificSuiteMsiNative]::MsiOpenDatabaseW($resolved, [IntPtr]::Zero, [ref] $databaseHandle)
        $packageResult = [ScientificSuiteMsiNative]::MsiOpenPackageExW($resolved, 0, [ref] $packageHandle)
        return [ordered]@{
            path = $resolved
            sha256 = (Get-FileHash -LiteralPath $resolved -Algorithm SHA256).Hash.ToLowerInvariant()
            MsiOpenDatabaseW = $databaseResult
            MsiOpenPackageExW = $packageResult
            package_message = ([ComponentModel.Win32Exception]::new([int] $packageResult)).Message
        }
    }
    finally {
        if ($packageHandle) { [void] [ScientificSuiteMsiNative]::MsiCloseHandle($packageHandle) }
        if ($databaseHandle) { [void] [ScientificSuiteMsiNative]::MsiCloseHandle($databaseHandle) }
    }
}

function Invoke-LoggedProcess {
    param([string] $FilePath, [string[]] $Arguments, [string] $Name, [int[]] $AllowedExitCodes = @(0))
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $FilePath
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    foreach ($argument in $Arguments) { $start.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $start
    try {
        [void] $process.Start()
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(300000)) {
            $process.Kill($true)
            throw "$Name exceeded five minutes."
        }
        $stdout.GetAwaiter().GetResult() | Set-Content -LiteralPath (Join-Path $logs "$Name.stdout.txt") -Encoding utf8
        $stderr.GetAwaiter().GetResult() | Set-Content -LiteralPath (Join-Path $logs "$Name.stderr.txt") -Encoding utf8
        $exitCode = $process.ExitCode
        if ($exitCode -notin $AllowedExitCodes) { throw "$Name returned exit code $exitCode." }
        return $exitCode
    }
    finally { $process.Dispose() }
}

$report = [ordered]@{
    started_utc = [DateTime]::UtcNow.ToString('o')
    finished_utc = $null
    operating_system = (Get-CimInstance Win32_OperatingSystem).Caption
    os_version = [Environment]::OSVersion.Version.ToString()
    runner_image = $env:ImageOS
    native_windows11_tested = $false
    only_native_open = [bool] $OnlyNativeOpen
    expected_sha256 = $CandidateSha256.ToLowerInvariant()
    baseline = $null
    candidate = $null
    install_exit_code = $null
    converter_help_exit_code = $null
    uninstall_exit_code = $null
    result = 'failed'
    error = $null
}
$installAttempted = $false
$failure = $null
$candidate = $null
$previousUi = [ScientificSuiteMsiNative]::MsiSetInternalUI(2, [IntPtr]::Zero)
$installDirectory = Join-Path $env:LOCALAPPDATA "Didi's Scientific IMC Suite"
try {
    $candidate = (Resolve-Path -LiteralPath $CandidatePath).Path
    $actualHash = (Get-FileHash -LiteralPath $candidate -Algorithm SHA256).Hash
    if ($actualHash -ne $CandidateSha256) { throw "Candidate SHA-256 mismatch: $actualHash" }
    if ($BaselinePath) {
        $report.baseline = Get-NativeOpenResult $BaselinePath
        Write-Host "Baseline native MSI results: database=$($report.baseline.MsiOpenDatabaseW), package=$($report.baseline.MsiOpenPackageExW)"
    }
    $report.candidate = Get-NativeOpenResult $candidate
    if ($report.candidate.MsiOpenDatabaseW -ne 0 -or $report.candidate.MsiOpenPackageExW -ne 0) {
        throw "Candidate native MSI open failed: $($report.candidate | ConvertTo-Json -Compress)"
    }
    if (-not $OnlyNativeOpen) {
        if (Test-Path -LiteralPath $installDirectory) {
            throw "Refusing to alter an existing installation at $installDirectory. Use an isolated runner or -OnlyNativeOpen."
        }
        $installAttempted = $true
        $report.install_exit_code = Invoke-LoggedProcess msiexec.exe @('/i', $candidate, '/qn', '/norestart', '/L*v', (Join-Path $logs 'install.log')) 'install' @(0, 3010)
        foreach ($executable in $executables) {
            if (-not (Test-Path -LiteralPath (Join-Path $installDirectory $executable) -PathType Leaf)) {
                throw "Installed executable missing: $executable"
            }
        }
        $report.converter_help_exit_code = Invoke-LoggedProcess (Join-Path $installDirectory 'imc_convert.exe') @('--help') 'converter-help'
        $helpText = Get-Content -LiteralPath (Join-Path $logs 'converter-help.stdout.txt') -Raw
        if ($helpText -notmatch 'imc_convert INPUT') { throw 'The installed converter did not return the expected help text.' }
        if ($RequireReleaseTools) {
            foreach ($tool in @('imc_test', 'imc_finalize', 'imc_studio', 'imc_compare_runs')) {
                [void] (Invoke-LoggedProcess (Join-Path $installDirectory "$tool.exe") @('--help') "$tool-help")
            }
        }
    }
    $report.result = 'passed'
}
catch {
    $failure = $_.Exception.ToString()
    $report.error = $failure
}
finally {
    if ($installAttempted) {
        try {
            $report.uninstall_exit_code = Invoke-LoggedProcess msiexec.exe @('/x', $candidate, '/qn', '/norestart', '/L*v', (Join-Path $logs 'uninstall.log')) 'uninstall' @(0, 3010, 1605)
            foreach ($executable in $executables) {
                if (Test-Path -LiteralPath (Join-Path $installDirectory $executable)) { throw "Uninstall left $executable behind." }
            }
        }
        catch {
            $failure = "$failure`nUninstall: $($_.Exception)"
            $report.result = 'failed'
            $report.error = $failure
        }
    }
    $report.finished_utc = [DateTime]::UtcNow.ToString('o')
    [void] [ScientificSuiteMsiNative]::MsiSetInternalUI($previousUi, [IntPtr]::Zero)
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $logs 'result.json') -Encoding utf8
    $summary = @"
Native MSI validation: **$($report.result)**

OS: $($report.operating_system), $($report.os_version). This run does not validate Windows 11.

Candidate SHA-256: ``$($report.expected_sha256)``

Native API results, MSI execution logs and installed converter output are in the uploaded artifact.
"@
    $summary | Set-Content -LiteralPath (Join-Path $logs 'summary.md') -Encoding utf8
    if ($env:GITHUB_STEP_SUMMARY) { $summary | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Encoding utf8 }
    Write-Host ($report | ConvertTo-Json -Depth 8)
}
if ($failure) { throw $failure }
