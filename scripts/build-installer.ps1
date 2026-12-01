<#
.SYNOPSIS
  Builds Wren's installers: the per-user NSIS setup and the per-machine MSI, signed when a
  certificate is configured, with SHA256SUMS.txt beside them.

.DESCRIPTION
  1. Builds wren-cli.exe (release); it is installed as <install>\bin\wren-cli.exe.
  2. Writes target\wren-bundle.conf.json, merged over crates\wren-app\tauri.conf.json:
     the CLI as a resource, scripts\sign.ps1 as the signing command, the MSI's numeric
     version, and updater artefacts when asked.
  3. Runs `tauri build` (or `tauri bundle -BundleOnly`, which reuses target\release).
  4. Writes target\release\bundle\SHA256SUMS.txt for the installers (and .sig files).

  -CompileOnly stops after compiling (steps 1 and 2 and `tauri build --no-bundle`): nothing
  is signed or packaged. The release workflow compiles this way with no secrets present, so
  no dependency's build script can read the signing keys, then runs -BundleOnly with them.

  Signing: see scripts\sign.ps1 (WREN_SIGN_THUMBPRINT, WREN_SIGN_TIMESTAMP_URLS,
  WREN_SIGN_COMMAND). Updater artefacts need TAURI_SIGNING_PRIVATE_KEY (the key file's
  contents or path) and TAURI_SIGNING_PRIVATE_KEY_PASSWORD (empty if none).

  Prerequisites: scripts\fetch-deps.ps1 and `npm ci --prefix ui` have run.

.PARAMETER VersionOverride
  Package the binaries in target\release under another version number. Only for installer
  tests (an "older" installer to upgrade from); the binaries keep their real version.

.EXAMPLE
  powershell -File scripts\build-installer.ps1
  powershell -File scripts\build-installer.ps1 -RequireSigning -UpdaterArtifacts
#>
param(
    [ValidateSet('nsis', 'msi')]
    [string[]] $Bundles = @('nsis', 'msi'),
    [switch] $RequireSigning,
    [switch] $UpdaterArtifacts,
    [switch] $BundleOnly,
    [switch] $CompileOnly,
    [string] $VersionOverride
)

$ErrorActionPreference = 'Stop'
if ($BundleOnly -and $CompileOnly) { throw 'Use -BundleOnly or -CompileOnly, not both.' }
if ($CompileOnly -and ($UpdaterArtifacts -or $RequireSigning)) { throw '-CompileOnly signs nothing; pass the signing options to the -BundleOnly run.' }
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'target\release'
$bundleDir = Join-Path $release 'bundle'

$metadata = cargo metadata --no-deps --format-version 1 --manifest-path (Join-Path $root 'Cargo.toml') | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -eq 'wren-app').version
if ($VersionOverride) { $version = $VersionOverride }
# Windows Installer versions are numeric (major.minor.build, the fourth part is ignored when
# comparing): 2.0.0-alpha.1 is packaged as 2.0.0. Upgrades between pre-releases of the same
# version work because the MSI allows same-version upgrades.
$msiVersion = ($version -split '[-+]')[0]

if ($RequireSigning) { $env:WREN_REQUIRE_SIGNING = '1' }
if ($UpdaterArtifacts -and -not $env:TAURI_SIGNING_PRIVATE_KEY) {
    throw '-UpdaterArtifacts needs TAURI_SIGNING_PRIVATE_KEY (the updater key, see docs/rewrite/decisions/release.md)'
}

if (-not $BundleOnly) {
    Write-Host '== wren-cli (release)'
    cargo build --release --locked -p wren-cli --manifest-path (Join-Path $root 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw 'cargo build -p wren-cli failed' }
}
$cli = Join-Path $release 'wren-cli.exe'
if (-not (Test-Path $cli)) { throw "$cli is missing" }

$signScript = Join-Path $PSScriptRoot 'sign.ps1'
$overlay = [ordered]@{
    bundle = [ordered]@{
        createUpdaterArtifacts = [bool]$UpdaterArtifacts
        resources              = @{ ($cli -replace '\\', '/') = 'bin/wren-cli.exe' }
        windows                = [ordered]@{
            signCommand = [ordered]@{
                cmd  = 'powershell.exe'
                args = @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', $signScript, '%1')
            }
            wix         = @{ version = $msiVersion }
        }
    }
}
if ($VersionOverride) { $overlay.Insert(0, 'version', $VersionOverride) }
$overlayPath = Join-Path $root 'target\wren-bundle.conf.json'
New-Item -ItemType Directory -Force (Split-Path $overlayPath) | Out-Null
# UTF-8 without a byte order mark (Windows PowerShell's Set-Content would add one).
[IO.File]::WriteAllText($overlayPath, ($overlay | ConvertTo-Json -Depth 10), [Text.UTF8Encoding]::new($false))

# Update signatures from an earlier build of this version would no longer match.
Get-ChildItem (Join-Path $bundleDir 'nsis'), (Join-Path $bundleDir 'msi') -Filter "*_${version}_x64*.sig" -ErrorAction SilentlyContinue |
    Remove-Item -Force

if ($CompileOnly) {
    Write-Host "== tauri build --no-bundle, version $version"
    node (Join-Path $root 'ui\scripts\tauri.mjs') build --no-bundle --ci --config $overlayPath
    if ($LASTEXITCODE -ne 0) { throw 'tauri build --no-bundle failed' }
    return
}

$verb = if ($BundleOnly) { 'bundle' } else { 'build' }
Write-Host "== tauri $verb ($($Bundles -join ', ')), version $version"
# node directly, not `npm run tauri --`: Windows PowerShell drops the `--`, and npm then
# takes the options for itself.
node (Join-Path $root 'ui\scripts\tauri.mjs') $verb --bundles ($Bundles -join ',') --ci --config $overlayPath
if ($LASTEXITCODE -ne 0) { throw "tauri $verb failed" }

$artefacts = @()
if ($Bundles -contains 'nsis') { $artefacts += Get-ChildItem (Join-Path $bundleDir 'nsis') -Filter "*_${version}_x64-setup.exe*" }
if ($Bundles -contains 'msi') { $artefacts += Get-ChildItem (Join-Path $bundleDir 'msi') -Filter "*_${version}_x64_*.msi*" }
if (-not ($artefacts | Where-Object Extension -in '.exe', '.msi')) { throw "no installer for $version found under $bundleDir" }

if ($VersionOverride) {
    # A test installer: leave the real build's SHA256SUMS.txt alone.
    $artefacts | Select-Object -ExpandProperty FullName
    return
}
$sums = $artefacts | Sort-Object Name | ForEach-Object {
    '{0} *{1}' -f (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLowerInvariant(), $_.Name
}
$sumsPath = Join-Path $bundleDir 'SHA256SUMS.txt'
Set-Content -Path $sumsPath -Value $sums -Encoding ascii
Write-Host "== SHA-256 ($sumsPath)"
$sums | ForEach-Object { Write-Host "  $_" }
$artefacts | Select-Object -ExpandProperty FullName
