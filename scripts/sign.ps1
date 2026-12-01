<#
.SYNOPSIS
  Signs one file. The Tauri bundler calls this for every binary it packages, the NSIS
  uninstaller and the installers themselves (bundle.windows.signCommand, set by
  scripts\build-installer.ps1).

.DESCRIPTION
  Signs with the code-signing certificate whose SHA-1 thumbprint is in WREN_SIGN_THUMBPRINT
  (from the CurrentUser or LocalMachine "My" store): SHA-256 file digest, and an RFC 3161
  timestamp from the first of WREN_SIGN_TIMESTAMP_URLS (space-separated) that answers, each
  tried twice, so a signature stays valid after the certificate expires (S6).

  WREN_SIGN_COMMAND, if set, is run instead with the file path as its last argument, for a
  certificate kept in a cloud HSM (for example Azure Trusted Signing's signtool dlib).

  With neither set, the file is left unsigned and the script succeeds, unless
  WREN_REQUIRE_SIGNING=1 (release builds), when it fails.

  signtool comes from TAURI_WINDOWS_SIGNTOOL_PATH or the newest Windows 10/11 SDK.
#>
param([Parameter(Mandatory)][string] $File)

$ErrorActionPreference = 'Stop'
$name = Split-Path -Leaf $File

if ($env:WREN_SIGN_COMMAND) {
    Write-Host "sign      $name (WREN_SIGN_COMMAND)"
    & cmd.exe /d /c "$env:WREN_SIGN_COMMAND `"$File`""
    if ($LASTEXITCODE -ne 0) { throw "WREN_SIGN_COMMAND failed for $File (exit code $LASTEXITCODE)" }
    exit 0
}

$thumbprint = ($env:WREN_SIGN_THUMBPRINT -replace '\s', '').ToUpperInvariant()
if (-not $thumbprint) {
    if ($env:WREN_REQUIRE_SIGNING -eq '1') {
        throw "WREN_REQUIRE_SIGNING=1 but no certificate is configured (WREN_SIGN_THUMBPRINT or WREN_SIGN_COMMAND); $name was not signed"
    }
    Write-Host "unsigned  $name (no certificate configured)"
    exit 0
}

function Find-SignTool {
    if ($env:TAURI_WINDOWS_SIGNTOOL_PATH -and (Test-Path $env:TAURI_WINDOWS_SIGNTOOL_PATH)) {
        return $env:TAURI_WINDOWS_SIGNTOOL_PATH
    }
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $found = Get-ChildItem -Path $kits -Filter signtool.exe -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.Directory.Name -eq 'x64' } |
        Sort-Object { [version]($_.Directory.Parent.Name -replace '[^0-9.]', '0') } -Descending |
        Select-Object -First 1
    if (-not $found) { throw 'signtool.exe not found; install the Windows SDK or set TAURI_WINDOWS_SIGNTOOL_PATH' }
    return $found.FullName
}

$signtool = Find-SignTool
$common = @('sign', '/sha1', $thumbprint, '/fd', 'sha256', '/d', 'Wren')
$urls = @($env:WREN_SIGN_TIMESTAMP_URLS -split '\s+' | Where-Object { $_ })

if ($urls.Count -eq 0) {
    Write-Host "sign      $name (no timestamp)"
    & $signtool @common $File | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "signtool failed for $File (exit code $LASTEXITCODE)" }
    exit 0
}

foreach ($url in $urls) {
    foreach ($attempt in 1, 2) {
        Write-Host "sign      $name (timestamp $url, attempt $attempt)"
        & $signtool @common /tr $url /td sha256 $File | Out-Host
        if ($LASTEXITCODE -eq 0) { exit 0 }
        Start-Sleep -Seconds (3 * $attempt)
    }
}
throw "signtool failed for $File with every timestamp server: $($urls -join ', ')"
