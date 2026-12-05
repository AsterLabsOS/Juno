#Requires -Version 5.1
<#
.SYNOPSIS
  Install or upgrade Juno for Windows.

.DESCRIPTION
  Downloads a released Juno binary from GitHub, verifies its SHA-256 digest
  when a SHA256SUMS asset is available, installs it under the user's local
  application data, and adds the install directory to the user PATH.

.EXAMPLE
  .\install.ps1

.EXAMPLE
  .\install.ps1 -Version v1.0.0

.EXAMPLE
  .\install.ps1 -Upgrade

.EXAMPLE
  .\install.ps1 -SelfUpdate
#>
[CmdletBinding()]
param(
    [switch]$Upgrade,
    [switch]$SelfUpdate,
    [switch]$Force,
    [switch]$NoPath,
    [switch]$Help,
    [string]$Version,
    [string]$InstallDir
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = 'AsterLabsOS/Juno'
$Asset = 'juno-windows-x86_64.zip'
$Headers = @{
    'User-Agent' = 'juno-install'
    'Accept'     = 'application/vnd.github+json'
}

function Show-Usage {
    @"
Juno installer for Windows

Usage:
  .\install.ps1 [options]

Options:
  -Upgrade          Upgrade an existing installation (the default behavior).
  -SelfUpdate       Download the latest installer and run it.
  -Version <tag>    Install a specific release, for example v1.0.0.
  -InstallDir <dir> Install into a custom directory.
  -NoPath           Do not modify the user PATH.
  -Force            Reinstall even when the requested version is installed.
  -Help             Show this help.

Environment:
  JUNO_HOME         Install root; the binary is placed in <JUNO_HOME>\bin.
  JUNO_VERSION      Default release tag when -Version is not supplied.
"@ | Write-Host
}

function Get-LatestTag {
    try {
        $release = Invoke-RestMethod `
            -Uri "https://api.github.com/repos/$Repo/releases/latest" `
            -Headers $Headers
        if ($release -and $release.tag_name) {
            return [string]$release.tag_name
        }
    } catch {
        Write-Verbose "Could not query the latest release: $_"
    }
    return $null
}

function Resolve-Tag([string]$Requested) {
    if ([string]::IsNullOrWhiteSpace($Requested) -or $Requested -eq 'latest') {
        $latest = Get-LatestTag
        if ($latest) { return $latest }
        return 'latest'
    }
    if ($Requested.StartsWith('v')) { return $Requested }
    return "v$Requested"
}

function Get-InstalledVersion {
    $exe = Join-Path $InstallDir 'juno.exe'
    if (-not (Test-Path $exe)) { return $null }
    try {
        $output = & $exe --version 2>$null
        if ($output -match '\S+\s+(\S+)') {
            return [string]$Matches[1]
        }
    } catch {
        Write-Verbose "Could not read the installed version: $_"
    }
    return $null
}

function Save-Url([string]$Url, [string]$Path) {
    Invoke-WebRequest -Uri $Url -OutFile $Path -UseBasicParsing -Headers $Headers
}

function Add-ToUserPath([string]$Directory) {
    if ($NoPath) { return }
    $trimmed = $Directory.TrimEnd('\', '/')
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($null -eq $userPath) { $userPath = '' }
    $parts = $userPath -split ';' | Where-Object { $_ -ne '' }
    $already = $false
    foreach ($part in $parts) {
        if ($part.TrimEnd('\', '/') -ieq $trimmed) {
            $already = $true
            break
        }
    }
    if (-not $already) {
        $newPath = if ($userPath.TrimEnd(';')) {
            $userPath.TrimEnd(';') + ';' + $Directory
        } else {
            $Directory
        }
        [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        Write-Host "Added $Directory to the user PATH."
    }
    $sessionParts = $env:Path -split ';'
    if (($sessionParts | Where-Object { $_.TrimEnd('\', '/') -ieq $trimmed }).Count -eq 0) {
        $env:Path = "$Directory;$env:Path"
    }
}

if ($Help) {
    Show-Usage
    exit 0
}

# Architecture. Windows ARM64 runs the x64 build under emulation.
$architecture = $env:PROCESSOR_ARCHITECTURE
try {
    $architecture = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
} catch {
    Write-Verbose "Falling back to PROCESSOR_ARCHITECTURE"
}
switch ($architecture.ToUpperInvariant()) {
    'X64'   { $Asset = 'juno-windows-x86_64.zip' }
    'AMD64' { $Asset = 'juno-windows-x86_64.zip' }
    'ARM64' { $Asset = 'juno-windows-x86_64.zip' }
    default { throw "Unsupported Windows architecture: $architecture" }
}

if (-not $InstallDir) {
    if ($env:JUNO_HOME) {
        $InstallDir = Join-Path $env:JUNO_HOME 'bin'
    } elseif ($env:LOCALAPPDATA) {
        $InstallDir = Join-Path $env:LOCALAPPDATA 'Juno\bin'
    } else {
        $InstallDir = Join-Path $HOME '.juno\bin'
    }
}
$InstallDir = [IO.Path]::GetFullPath($InstallDir)

if (-not $Version) { $Version = $env:JUNO_VERSION }

if ($SelfUpdate) {
    $temp = Join-Path ([IO.Path]::GetTempPath()) ("juno-self-update-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $temp -Force | Out-Null
    $script = Join-Path $temp 'install.ps1'
    $urls = @(
        "https://github.com/$Repo/releases/latest/download/install.ps1",
        "https://raw.githubusercontent.com/$Repo/master/install.ps1"
    )
    $downloaded = $false
    foreach ($url in $urls) {
        try {
            Save-Url $url $script
            $downloaded = $true
            break
        } catch {
            Write-Verbose "Could not fetch $url"
        }
    }
    if (-not $downloaded) {
        throw "Could not download the latest Juno installer."
    }
    $splat = @{ Upgrade = $true }
    if ($Version) { $splat.Version = $Version }
    if ($InstallDir) { $splat.InstallDir = $InstallDir }
    if ($Force) { $splat.Force = $true }
    if ($NoPath) { $splat.NoPath = $true }
    & $script @splat
    exit $LASTEXITCODE
}

$tag = Resolve-Tag $Version
$installed = Get-InstalledVersion
if (-not $Force -and $installed -and $tag -ne 'latest' -and $installed -ieq $tag) {
    Write-Host "Juno $tag is already installed."
    Add-ToUserPath $InstallDir
    Write-Host "Binary: $(Join-Path $InstallDir 'juno.exe')"
    exit 0
}

$base = if ($tag -eq 'latest') {
    "https://github.com/$Repo/releases/latest/download"
} else {
    "https://github.com/$Repo/releases/download/$tag"
}

$temp = Join-Path ([IO.Path]::GetTempPath()) ("juno-install-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $temp -Force | Out-Null
try {
    $archive = Join-Path $temp $Asset
    Write-Host "Downloading Juno $tag..."
    Save-Url "$base/$Asset" $archive

    $checksums = Join-Path $temp 'SHA256SUMS'
    $verified = $false
    try {
        Save-Url "$base/SHA256SUMS" $checksums
        $line = Get-Content $checksums | Where-Object { $_ -match "\s+\*?$([regex]::Escape($Asset))\s*$" } | Select-Object -First 1
        if ($line) {
            $expected = ($line -split '\s+')[0].ToUpperInvariant()
            $actual = (Get-FileHash -Algorithm SHA256 -Path $archive).Hash.ToUpperInvariant()
            if ($expected -ne $actual) {
                throw "Checksum mismatch for $Asset. Expected $expected, got $actual."
            }
            $verified = $true
            Write-Host "Verified SHA-256 digest."
        }
    } catch {
        if ($_.Exception.Message -like 'Checksum mismatch*') { throw }
        Write-Warning "SHA256SUMS is unavailable for this release; continuing without digest verification."
    }

    $extract = Join-Path $temp 'extract'
    New-Item -ItemType Directory -Path $extract -Force | Out-Null
    Expand-Archive -Path $archive -DestinationPath $extract -Force
    $exe = Get-ChildItem -Path $extract -Filter 'juno.exe' -Recurse | Select-Object -First 1
    if (-not $exe) {
        throw "The downloaded archive does not contain juno.exe."
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $destination = Join-Path $InstallDir 'juno.exe'
    $staging = "$destination.new"
    Copy-Item -Path $exe.FullName -Destination $staging -Force
    Unblock-File -Path $staging -ErrorAction SilentlyContinue
    Move-Item -Path $staging -Destination $destination -Force

    Add-ToUserPath $InstallDir

    Write-Host ""
    Write-Host "Juno $tag installed."
    Write-Host "  binary: $destination"
    if (-not $verified) {
        Write-Host "  note:   this release did not provide a SHA256SUMS asset"
    }
    Write-Host ""
    Write-Host "Restart your terminal, then run:"
    Write-Host "  juno --version"
    Write-Host "  juno init my-app"
} finally {
    Remove-Item -Path $temp -Recurse -Force -ErrorAction SilentlyContinue
}
