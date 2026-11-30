<#
.SYNOPSIS
  Downloads the native speech engine library and speech models, checking every file
  against a pinned SHA-256 before it is used.

.DESCRIPTION
  - sherpa-onnx libraries (DLLs and import libraries): placed in .deps\dl, where .cargo\config.toml points
    sherpa-onnx-sys (SHERPA_ONNX_ARCHIVE_DIR). Without this the build script would download
    the archive itself with no hash check.
  - Speech models: extracted to .deps\models\<model id>, the layout wren-speech looks for.
    The app verifies each model file's own SHA-256 again before loading it.

  Files already present with the right hash are not downloaded again.

.PARAMETER Models
  Model ids to fetch. Default: the bundled model only. Use 'all' for every model.

.EXAMPLE
  powershell -File scripts\fetch-deps.ps1
  powershell -File scripts\fetch-deps.ps1 -Models all
#>
param(
    [string[]] $Models = @('parakeet-tdt-110m-en'),
    [switch] $NoLibrary
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path -Parent $PSScriptRoot
$dl = Join-Path $root '.deps\dl'
$modelRoot = Join-Path $root '.deps\models'
New-Item -ItemType Directory -Force $dl, $modelRoot | Out-Null

$release = 'https://github.com/k2-fsa/sherpa-onnx/releases/download'

# SHA-256 of the sherpa-onnx library archive was recorded on first download (2026-11-28)
# from the official v2.0.3 GitHub release; model archive hashes match
# docs/rewrite/decisions/engine.md.
$library = @{
    Name   = 'sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-lib.tar.bz2'
    Url    = "$release/v2.0.3/sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-lib.tar.bz2"
    Sha256 = '61a0b0371b54554c65068f994c83de482e78928fa9d0b7dfb7c35a451595e7fb'
}
$catalogue = [ordered]@{
    'parakeet-tdt-110m-en'    = @{
        Name   = 'sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8.tar.bz2'
        Sha256 = 'f628312e9fdf8686374cb01a69425c41732529d540860311f16f37cbc32cfe9b'
    }
    'parakeet-tdt-0.6b-v2-en' = @{
        Name   = 'sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8.tar.bz2'
        Sha256 = '6fc4426b54aa549a0019b8a75b8dea59164e71790a37ac56a045ad57f915f714'
    }
    'parakeet-tdt-0.6b-v3'    = @{
        Name   = 'sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2'
        Sha256 = '1495e91b59d7fc53ddca91f3431758ec99f8fa253fdb0e1e851be0f72b14b0f9'
    }
}

function Get-Verified([string] $url, [string] $path, [string] $sha256) {
    if (Test-Path $path) {
        if ((Get-FileHash -Algorithm SHA256 $path).Hash -eq $sha256) {
            Write-Host "ok        $(Split-Path -Leaf $path)"
            return
        }
        Remove-Item -Force $path
    }
    $partial = "$path.partial"
    Write-Host "download  $url"
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $partial
    $actual = (Get-FileHash -Algorithm SHA256 $partial).Hash
    if ($actual -ne $sha256) {
        Remove-Item -Force $partial
        throw "SHA-256 mismatch for ${url}: expected $sha256, got $actual"
    }
    Move-Item -Force $partial $path
    Write-Host "verified  $(Split-Path -Leaf $path)"
}

if (-not $NoLibrary) {
    $libArchive = Join-Path $dl $library.Name
    Get-Verified $library.Url $libArchive $library.Sha256
    # The two DLLs the installer ships beside wren.exe (crates\wren-app\tauri.conf.json,
    # bundle.resources), taken from the same verified archive the build links against.
    $bin = Join-Path $root '.deps\bin'
    $dlls = @('sherpa-onnx-c-api.dll', 'onnxruntime.dll')
    if (($dlls | Where-Object { -not (Test-Path (Join-Path $bin $_)) }).Count -gt 0) {
        $staging = Join-Path $root '.deps\.extract-lib'
        if (Test-Path $staging) { Remove-Item -Recurse -Force $staging }
        New-Item -ItemType Directory -Force $staging, $bin | Out-Null
        & (Join-Path $env:SystemRoot 'System32\tar.exe') -xjf $libArchive -C $staging
        if ($LASTEXITCODE -ne 0) { throw "tar failed for $libArchive" }
        foreach ($dll in $dlls) {
            $found = Get-ChildItem -Recurse -File $staging -Filter $dll | Select-Object -First 1
            if (-not $found) { throw "$dll not found in $($library.Name)" }
            Copy-Item -Force $found.FullName (Join-Path $bin $dll)
        }
        Remove-Item -Recurse -Force $staging
        Write-Host "extracted $($dlls -join ', ') in .deps\bin"
    } else {
        Write-Host "present   $($dlls -join ', ') in .deps\bin"
    }
}

if ($Models -contains 'all') { $Models = @($catalogue.Keys) }
foreach ($id in $Models) {
    $entry = $catalogue[$id]
    if (-not $entry) { throw "Unknown model '$id'. Known: $($catalogue.Keys -join ', ')" }
    $archive = Join-Path $dl $entry.Name
    Get-Verified "$release/asr-models/$($entry.Name)" $archive $entry.Sha256
    $target = Join-Path $modelRoot $id
    if (Test-Path (Join-Path $target 'tokens.txt')) {
        Write-Host "present   models\$id"
        continue
    }
    $staging = Join-Path $modelRoot ".extract-$id"
    if (Test-Path $staging) { Remove-Item -Recurse -Force $staging }
    New-Item -ItemType Directory $staging | Out-Null
    # Windows' own tar (bsdtar, Windows 10 1803 and later). Not whatever `tar` is first on
    # PATH: Git's GNU tar reads "D:\..." as a remote host.
    & (Join-Path $env:SystemRoot 'System32\tar.exe') -xjf $archive -C $staging
    if ($LASTEXITCODE -ne 0) { throw "tar failed for $archive" }
    $inner = Get-ChildItem -Directory $staging | Select-Object -First 1
    if (Test-Path $target) { Remove-Item -Recurse -Force $target }
    Move-Item $inner.FullName $target
    Remove-Item -Recurse -Force $staging
    Write-Host "extracted models\$id"
}
