[CmdletBinding()]
param(
    # WiX 6 CLI (wix.exe on PATH or the path to a portable wix.dll).
    [string] $Wix = 'wix'
)

$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'
$repo = Split-Path -Parent $PSScriptRoot

if (Test-Path -LiteralPath $Wix -PathType Leaf) {
    $Wix = (Resolve-Path -LiteralPath $Wix).Path
}

# Global Cargo flags take precedence over target-specific flags. Apply the
# packaging flags only during this build and restore the caller's environment.
$buildEnv = @{
    CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
    CARGO_ENCODED_RUSTFLAGS = $null
    RUSTFLAGS = $null
}
$previousEnv = @{}
Push-Location -LiteralPath $repo
try {
    $metadataJson = cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed.' }
    $metadata = $metadataJson | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'scientific_suite').version

    foreach ($name in $buildEnv.Keys) {
        $previousEnv[$name] = [Environment]::GetEnvironmentVariable($name)
        if ($null -eq $buildEnv[$name]) {
            Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($name, $buildEnv[$name])
        }
    }

    cargo build --locked --release --bins --target $target
    if ($LASTEXITCODE -ne 0) { throw 'The Windows release build failed.' }

    $binaries = Join-Path $metadata.target_directory "$target/release"
    $installer = Join-Path $metadata.target_directory "installer/Didi-Scientific-IMC-Suite-Setup-$version-x64.msi"
    $wixArguments = @(
        'build', '-arch', 'x64', '-d', "AppVersion=$version",
        '-b', $binaries, '-b', $repo, '-pdbtype', 'none',
        (Join-Path $PSScriptRoot 'ScientificSuite.wxs'), '-o', $installer
    )
    if ($Wix.EndsWith('.dll', [StringComparison]::OrdinalIgnoreCase)) {
        dotnet $Wix @wixArguments
    } else {
        & $Wix @wixArguments
    }
    if ($LASTEXITCODE -ne 0) { throw 'WiX could not build the installer.' }
    Get-Item -LiteralPath $installer
}
finally {
    foreach ($name in $previousEnv.Keys) {
        if ($null -eq $previousEnv[$name]) {
            Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($name, $previousEnv[$name])
        }
    }
    Pop-Location
}
