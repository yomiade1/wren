<#
.SYNOPSIS
  Writes latest.json, the update manifest the app reads (tauri.conf.json, plugins.updater),
  for an NSIS installer built with updater artefacts (build-installer.ps1 -UpdaterArtifacts).

.DESCRIPTION
  The manifest names the version, the installer's download URL and its minisign signature
  (the .sig file beside it). Only the per-user NSIS installer is listed: MSI installs do not
  update themselves (crates/wren-app/src/updates.rs).

  The app trusts the signature, not this file: the signature is checked against the public
  key built into Wren and must name the same version (requireSignedVersion).

.EXAMPLE
  ./scripts/write-update-manifest.ps1 -Version 2.0.0 `
      -BaseUrl https://github.com/yomiade1/wren/releases/download/v2.0.0 -Out latest.json
#>
param(
    [Parameter(Mandatory)][string] $Version,
    [Parameter(Mandatory)][string] $BaseUrl,
    [string] $Notes = '',
    [string] $BundleDir,
    [string] $Out
)

$ErrorActionPreference = 'Stop'
# Defaults here, not in param(): Windows PowerShell leaves $PSScriptRoot empty there.
if (-not $BundleDir) { $BundleDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'target\release\bundle' }
if (-not $Out) { $Out = Join-Path $BundleDir 'latest.json' }
$installer = Get-ChildItem (Join-Path $BundleDir 'nsis') -Filter "*_${Version}_x64-setup.exe" | Select-Object -First 1
if (-not $installer) { throw "no NSIS installer for $Version in $BundleDir\nsis" }
$sigPath = "$($installer.FullName).sig"
if (-not (Test-Path $sigPath)) { throw "$sigPath is missing; build with -UpdaterArtifacts" }
$signature = (Get-Content -Raw $sigPath).Trim()

$entry = [ordered]@{
    signature = $signature
    url       = "$($BaseUrl.TrimEnd('/'))/$([Uri]::EscapeDataString($installer.Name))"
}
$manifest = [ordered]@{
    version   = $Version
    notes     = $Notes
    pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
    platforms = [ordered]@{
        # The updater looks for `windows-x86_64-nsis` first, then `windows-x86_64`.
        'windows-x86_64-nsis' = $entry
        'windows-x86_64'      = $entry
    }
}
[IO.File]::WriteAllText($Out, ($manifest | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
Write-Host "wrote $Out for $($installer.Name)"
$Out
