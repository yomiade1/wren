<#
.SYNOPSIS
  Installs, upgrades and uninstalls Wren for real and checks what each step leaves behind.
  Run it only in a disposable Windows profile: CI does (see .github/workflows/ci.yml).

.DESCRIPTION
  It changes the current user's PATH (and, with -Msi, the system PATH), installs Wren into
  this profile, starts it, and deletes %LOCALAPPDATA%\Wren. The PATHs are put back at the
  end, but nothing else is: hence -Disposable, which is implied when $env:CI is 'true'.

  Checks (finding IDs from docs/rewrite/PLAN.md, Appendix A):
  - S1: a user PATH with %VARIABLES%, an empty entry and a REG_EXPAND_SZ type comes back
    byte for byte after install, upgrade and uninstall; <install>\bin is added exactly once.
  - I1: /D= with a trailing backslash installs to the folder without it; a drive root is never used.
  - I2: QuietUninstallString waits, returns 0, and the folder disappears afterwards.
  - I3/S2: integrations (PATH, Explorer verb, start with Windows) are removed by the
    uninstaller of the copy they point at; user data stays unless asked; a data folder that
    is a junction is never followed.
  - Upgrade over a running older version keeps settings, start with Windows and the PATH.
  - The installed wren-cli.exe (alone in bin\) finds the engine and model and transcribes.
  - With -ExpectSigned: every .exe and .dll installed, and the installers, have a valid
    Authenticode signature.
  - With -Msi (needs an administrator): per-machine install puts bin on the system PATH
    without changing other entries, and uninstall restores it exactly.

.EXAMPLE
  ./scripts/test-installer.ps1 -Installer target/release/bundle/nsis/Wren_2.0.0_x64-setup.exe `
      -OldInstaller old/Wren_1.9.0_x64-setup.exe -Version 2.0.0 -Msi target/release/bundle/msi/Wren_2.0.0_x64_en-US.msi `
      -SpeechWav .deps/models/parakeet-tdt-110m-en/test_wavs/0.wav -ExpectSigned
#>
param(
    [Parameter(Mandatory)][string] $Installer,
    [Parameter(Mandatory)][string] $Version,
    [string] $OldInstaller,
    [string] $Msi,
    [string] $SpeechWav,
    [switch] $ExpectSigned,
    [switch] $Disposable
)

$ErrorActionPreference = 'Stop'
if (-not ($Disposable -or $env:CI -eq 'true')) {
    throw 'This test installs Wren into this Windows profile, rewrites the PATH and deletes %LOCALAPPDATA%\Wren. Run it only in a disposable profile (CI does), with -Disposable.'
}

$Installer = (Resolve-Path $Installer).Path
if ($OldInstaller) { $OldInstaller = (Resolve-Path $OldInstaller).Path }
if ($Msi) { $Msi = (Resolve-Path $Msi).Path }
if ($SpeechWav) { $SpeechWav = (Resolve-Path $SpeechWav).Path }

$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Wren'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$defaultDir = Join-Path $env:LOCALAPPDATA 'Programs\Wren'
$dataDir = Join-Path $env:LOCALAPPDATA 'Wren'
$work = Join-Path ([IO.Path]::GetTempPath()) ("wren-installer-test-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $work | Out-Null
$failures = [Collections.Generic.List[string]]::new()
$passes = 0

function Check([bool] $ok, [string] $what) {
    if ($ok) { $script:passes++; Write-Host "  ok    $what" }
    else { $script:failures.Add($what); Write-Host "  FAIL  $what" -ForegroundColor Red }
}

# --- PATH, raw ---------------------------------------------------------------------------

function Get-EnvKey([string] $scope, [bool] $write = $false) {
    if ($scope -eq 'User') { return [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $write) }
    return [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SYSTEM\CurrentControlSet\Control\Session Manager\Environment', $write)
}
function Get-RawPath([string] $scope) {
    $key = Get-EnvKey $scope
    try {
        if ($null -eq $key.GetValue('Path')) { return $null }
        return [pscustomobject]@{
            Text = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            Kind = $key.GetValueKind('Path')
        }
    } finally { $key.Close() }
}
function Set-RawPath([string] $scope, $value) {
    $key = Get-EnvKey $scope $true
    try {
        if ($null -eq $value) { $key.DeleteValue('Path', $false) }
        else { $key.SetValue('Path', $value.Text, $value.Kind) }
    } finally { $key.Close() }
}
# What install.rs makes of the PATH: our entry at the end, a trailing `;` kept.
function Get-ExpectedPath([string] $base, [string] $bin) {
    if (-not $base) { return $bin }
    if ($base.EndsWith(';')) { return "$base$bin;" }
    return "$base;$bin"
}

# --- Helpers ------------------------------------------------------------------------------

function Invoke-Exe([string] $exe, [string] $arguments, [int] $timeoutSeconds = 600) {
    $p = Start-Process -FilePath $exe -ArgumentList $arguments -PassThru
    if (-not $p.WaitForExit($timeoutSeconds * 1000)) { $p.Kill(); throw "$exe $arguments timed out" }
    return $p.ExitCode
}
# Runs a console program with its output discarded and returns its exit code. Windows
# PowerShell turns a native program's stderr into errors, which `Stop` would make fatal.
function Invoke-Quiet([string] $exe, [string[]] $arguments) {
    $ErrorActionPreference = 'Continue'
    & $exe @arguments *> $null
    return $LASTEXITCODE
}
function Get-Uninstall { Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue }
function Get-RunValue { (Get-ItemProperty $runKey -ErrorAction SilentlyContinue).Wren }
function Get-Verb([string] $ext) {
    (Get-ItemProperty "HKCU:\Software\Classes\SystemFileAssociations\.$ext\shell\Wren.Transcribe\command" -ErrorAction SilentlyContinue).'(default)'
}
function Stop-Wren([string] $dir) {
    Get-Process wren -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($dir, 'OrdinalIgnoreCase') } | Stop-Process -Force
}
function Wait-For([scriptblock] $condition, [int] $seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) { if (& $condition) { return $true }; Start-Sleep -Milliseconds 500 }
    return [bool](& $condition)
}
function Start-InstalledWren([string] $dir) {
    Start-Process -FilePath (Join-Path $dir 'wren.exe') -ArgumentList '--background' | Out-Null
    $cli = Join-Path $dir 'bin\wren-cli.exe'
    return Wait-For { (Invoke-Quiet $cli @('status')) -eq 0 } 90
}
function Invoke-QuietUninstall([string] $extra = '') {
    $quiet = (Get-Uninstall).QuietUninstallString
    if ($quiet -notmatch '^"([^"]+)"\s+(.*)$') { throw "unexpected QuietUninstallString: $quiet" }
    $exe = $Matches[1]
    $arguments = $Matches[2]
    if ($extra) { $arguments = "$extra $arguments" }   # _?= must stay last
    return Invoke-Exe $exe $arguments
}
function Test-Signed([string] $path) {
    $sig = Get-AuthenticodeSignature $path
    Check ($sig.Status -eq 'Valid') "signed: $(Split-Path -Leaf $path) ($($sig.Status))"
}

function Assert-Installed([string] $dir, [string] $base, [string] $what) {
    $files = @('wren.exe', 'uninstall.exe', 'bin\wren-cli.exe', 'sherpa-onnx-c-api.dll', 'onnxruntime.dll',
        'models\parakeet-tdt-110m-en\encoder.int8.onnx', 'models\parakeet-tdt-110m-en\decoder.int8.onnx',
        'models\parakeet-tdt-110m-en\joiner.int8.onnx', 'models\parakeet-tdt-110m-en\tokens.txt')
    $missing = $files | Where-Object { -not (Test-Path (Join-Path $dir $_)) }
    Check (-not $missing) "${what}: every file installed ($($missing -join ', '))"
    $inBin = @(Get-ChildItem (Join-Path $dir 'bin') | Select-Object -ExpandProperty Name)
    Check (($inBin -join ',') -eq 'wren-cli.exe') "${what}: bin holds only wren-cli.exe ($($inBin -join ', '))"
    $u = Get-Uninstall
    Check ($null -ne $u -and $u.DisplayVersion -eq $Version) "${what}: Installed apps entry, version $Version ($($u.DisplayVersion))"
    Check ($u.InstallLocation -eq "`"$dir`"") "${what}: InstallLocation is the folder without a trailing backslash ($($u.InstallLocation))"
    Check ($u.QuietUninstallString -eq "`"$dir\uninstall.exe`" /S /INPLACE _?=$dir") "${what}: QuietUninstallString ($($u.QuietUninstallString))"
    $path = Get-RawPath 'User'
    Check ($path.Kind -eq 'ExpandString') "${what}: user PATH is still REG_EXPAND_SZ ($($path.Kind))"
    Check ($path.Text -ceq (Get-ExpectedPath $base "$dir\bin")) "${what}: user PATH is the old text plus $dir\bin, once (S1)`n          got: $($path.Text)"
}

function Assert-Uninstalled([string] $dir, [string] $base, [string] $what) {
    Check (-not (Test-Path (Join-Path $dir 'wren.exe'))) "${what}: wren.exe removed"
    Check ($null -eq (Get-Uninstall)) "${what}: Installed apps entry removed"
    Check (-not (Test-Path 'HKCU:\Software\The Wren authors')) "${what}: remembered install folder removed"
    $path = Get-RawPath 'User'
    Check ($path.Text -ceq $base -and $path.Kind -eq 'ExpandString') "${what}: user PATH is exactly as before, REG_EXPAND_SZ (S1)`n          got: $($path.Text) ($($path.Kind))"
    Check ($null -eq (Get-Verb 'wav') -and $null -eq (Get-Verb 'mp4')) "${what}: 'Transcribe with Wren' removed"
    Check ($null -eq (Get-RunValue)) "${what}: start with Windows removed"
    Check (-not (Test-Path (Join-Path ([Environment]::GetFolderPath('Programs')) 'Wren.lnk'))) "${what}: Start menu shortcut removed"
    Check (Wait-For { -not (Test-Path $dir) } 60) "${what}: install folder gone once the uninstaller exited (I2)"
}

# --- Setup --------------------------------------------------------------------------------

if (Get-Uninstall) { throw 'Wren is already installed in this profile; this test needs a clean one.' }
$originalUser = Get-RawPath 'User'
$originalMachine = Get-RawPath 'Machine'
$originalHome = [Environment]::GetEnvironmentVariable('WREN_TEST_HOME', 'User')

# A PATH an expanding writer would flatten: a defined %VARIABLE%, an empty entry, spaces.
[Environment]::SetEnvironmentVariable('WREN_TEST_HOME', 'C:\WrenTestHome', 'User')
$base = '%WREN_TEST_HOME%\tools;%USERPROFILE%\bin;;C:\Plain Folder'
if ($originalUser -and $originalUser.Text) { $base = "$base;$($originalUser.Text.TrimEnd(';'))" }
# Ending with a separator, as many real PATHs do: it must still be there after uninstall.
$base = "$base;"
Set-RawPath 'User' ([pscustomobject]@{ Text = $base; Kind = 'ExpandString' })

try {
    Write-Host "== A drive root is never used (I1)"
    # NSIS ignores /D= naming a drive root and installs to the usual folder. A substituted
    # drive stands in for the root, so nothing real is at risk if that ever changes.
    $letter = @('W', 'V', 'U', 'T', 'S') | Where-Object { -not (Test-Path "${_}:\") } | Select-Object -First 1
    $fakeRoot = Join-Path $work 'fake-root'
    New-Item -ItemType Directory -Force $fakeRoot | Out-Null
    subst "${letter}:" $fakeRoot
    try {
        $code = Invoke-Exe $Installer "/S /NS /D=${letter}:\"
        Check (-not (Get-ChildItem "${letter}:\" -Force)) "nothing installed at ${letter}:\ (exit code $code)"
        $u = Get-Uninstall
        Check ($null -eq $u -or $u.InstallLocation -eq "`"$defaultDir`"") "installed to the usual folder instead ($($u.InstallLocation))"
        if ($u) { Check ((Invoke-QuietUninstall) -eq 0) 'and uninstalled again' }
    } finally { subst "${letter}:" /D }
    Check (Wait-For { -not (Test-Path $defaultDir) } 60) 'clean before the next step'

    Write-Host "== A folder with ; or % in its name is refused"
    # <install>\bin goes on the PATH, where ; would split the entry and %NAME% would expand.
    foreach ($bad in @('Wren;Dir', 'Wren %TEMP% Dir')) {
        $badDir = Join-Path $work $bad
        $code = Invoke-Exe $Installer "/S /NS /D=$badDir"
        Check ($code -ne 0) "'$bad' refused (exit code $code)"
        Check (-not (Test-Path (Join-Path $badDir 'wren.exe'))) "'$bad': nothing installed"
        Check ($null -eq (Get-Uninstall)) "'$bad': no Installed apps entry"
        Check ((Get-RawPath 'User').Text -ceq $base) "'$bad': PATH untouched"
    }

    $settingsMarker = Join-Path $dataDir 'installer-test-marker.txt'
    if ($OldInstaller) {
        Write-Host "== Older version, running, then upgraded"
        Check ((Invoke-Exe $OldInstaller '/S') -eq 0) 'older version installed'
        Check ((Get-Uninstall).DisplayVersion -ne $Version) "older version registered ($((Get-Uninstall).DisplayVersion))"
        New-Item -ItemType Directory -Force $dataDir | Out-Null
        Set-Content $settingsMarker 'kept'
        Set-ItemProperty $runKey -Name Wren -Value "`"$defaultDir\wren.exe`" --background"
        Check (Start-InstalledWren $defaultDir) 'older version runs from the install folder'
        Check ((Invoke-Exe $Installer '/S') -eq 0) 'upgrade installed over the running copy'
        Check (-not (Get-Process wren -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$defaultDir\*" })) 'running copy was closed'
        Assert-Installed $defaultDir $base 'upgrade'
        Check (Test-Path $settingsMarker) 'upgrade: data folder kept'
        Check ((Get-RunValue) -eq "`"$defaultDir\wren.exe`" --background") 'upgrade: start with Windows kept'
    } else {
        Write-Host "== Fresh install"
        Check ((Invoke-Exe $Installer '/S') -eq 0) 'installed'
        Assert-Installed $defaultDir $base 'install'
        New-Item -ItemType Directory -Force $dataDir | Out-Null
        Set-Content $settingsMarker 'kept'
        Set-ItemProperty $runKey -Name Wren -Value "`"$defaultDir\wren.exe`" --background"
    }
    Check (Test-Path (Join-Path ([Environment]::GetFolderPath('Programs')) 'Wren.lnk')) 'Start menu shortcut'

    Write-Host "== wren-cli from the PATH a new terminal gets"
    $env:Path = (@((Get-RawPath 'Machine').Text, (Get-RawPath 'User').Text) | ForEach-Object { [Environment]::ExpandEnvironmentVariables($_) }) -join ';'
    $found = (Get-Command wren-cli -ErrorAction SilentlyContinue).Source
    Check ($found -eq "$defaultDir\bin\wren-cli.exe") "wren-cli resolves to the installed copy ($found)"
    Check ($null -eq (Get-Command onnxruntime.dll -ErrorAction SilentlyContinue | Where-Object Source -like "$defaultDir*")) 'engine DLLs are not on the PATH'
    $code = Invoke-Quiet 'wren-cli' @('status', '--data-dir', (Join-Path $work 'cli-data'))
    Check ($code -eq 3) "wren-cli status with Wren not running exits 3 ($code)"
    if ($SpeechWav) {
        $out = Join-Path $work 'out'
        New-Item -ItemType Directory -Force $out | Out-Null
        $code = Invoke-Quiet 'wren-cli' @('transcribe', '--txt', '-q', '--out-dir', $out, '--data-dir', (Join-Path $work 'cli-data'), $SpeechWav)
        $text = [string](Get-Content -Raw (Join-Path $out ([IO.Path]::ChangeExtension((Split-Path -Leaf $SpeechWav), 'txt'))) -ErrorAction SilentlyContinue)
        Check ($code -eq 0 -and $text -match '\w{3,}') "installed wren-cli transcribes with the bundled model (exit $code): $($text.Trim())"
    }

    Write-Host "== The installed app starts and registers its Explorer verb"
    Check (Start-InstalledWren $defaultDir) 'wren.exe runs from the install folder and answers wren-cli status'
    Check (Wait-For { (Get-Verb 'wav') -eq "`"$defaultDir\wren.exe`" --transcribe `"%1`"" } 30) '"Transcribe with Wren" points at the installed copy'

    if ($ExpectSigned) {
        Write-Host "== Signatures (S6)"
        Test-Signed $Installer
        Get-ChildItem $defaultDir -Recurse -Include *.exe, *.dll | ForEach-Object { Test-Signed $_.FullName }
    }

    Write-Host "== Quiet uninstall while Wren runs (I2, I3, S1)"
    Check ((Invoke-QuietUninstall) -eq 0) 'QuietUninstallString returned 0'
    Assert-Uninstalled $defaultDir $base 'uninstall'
    Check (Test-Path $settingsMarker) 'uninstall: data folder kept'

    Write-Host "== /D= with a trailing backslash (I1), then uninstall with data"
    $custom = Join-Path $work 'Wren Custom Dir'
    Check ((Invoke-Exe $Installer "/S /D=$custom\") -eq 0) 'installed to a folder given with a trailing backslash'
    Assert-Installed $custom $base 'custom folder'
    Check (-not ((Get-RawPath 'User').Text -like '*\\bin*')) 'no doubled backslash in the PATH entry'
    Check ((Invoke-QuietUninstall '/DELETEAPPDATA') -eq 0) 'uninstall with /DELETEAPPDATA returned 0'
    Assert-Uninstalled $custom $base 'custom folder uninstall'
    Check (-not (Test-Path $dataDir)) 'data folder deleted when asked'

    Write-Host "== A data folder that is a junction is never followed"
    $outside = Join-Path $work 'outside'
    New-Item -ItemType Directory -Force $outside | Out-Null
    Set-Content (Join-Path $outside 'keep.txt') 'keep'
    Check ((Invoke-Exe $Installer '/S') -eq 0) 'installed again'
    cmd /c mklink /J "$dataDir" "$outside" | Out-Null
    Check ((Invoke-QuietUninstall '/DELETEAPPDATA') -eq 0) 'uninstall with /DELETEAPPDATA returned 0'
    Check (Test-Path (Join-Path $outside 'keep.txt')) 'the junction target is untouched'
    Assert-Uninstalled $defaultDir $base 'junction uninstall'
    if (Test-Path $dataDir) { cmd /c rmdir "$dataDir" | Out-Null }

    if ($Msi) {
        Write-Host "== MSI, per machine"
        $machineBase = Get-RawPath 'Machine'
        # Give the system PATH a variable too, as a fresh Windows has (%SystemRoot%).
        $machineTest = [pscustomobject]@{ Text = "$($machineBase.Text.TrimEnd(';'));%WREN_TEST_HOME%\machine-tools"; Kind = 'ExpandString' }
        Set-RawPath 'Machine' $machineTest
        $programDir = Join-Path $env:ProgramFiles 'Wren'
        $log = Join-Path $work 'msi-install.log'
        Check ((Invoke-Exe 'msiexec.exe' "/i `"$Msi`" /qn /norestart /l*v `"$log`"") -eq 0) "MSI installed (log $log)"
        Check (Test-Path "$programDir\bin\wren-cli.exe") 'MSI: bin\wren-cli.exe installed'
        $after = Get-RawPath 'Machine'
        Check ($after.Kind -eq 'ExpandString') "MSI: system PATH is still REG_EXPAND_SZ ($($after.Kind))"
        $entries = $after.Text -split ';'
        Check ($after.Text.StartsWith($machineTest.Text, 'Ordinal')) "MSI: system PATH entries kept as written`n          got: $($after.Text)"
        Check (@($entries | Where-Object { $_.TrimEnd('\') -eq "$programDir\bin" }).Count -eq 1) 'MSI: bin added to the system PATH once'
        $code = Invoke-Quiet "$programDir\bin\wren-cli.exe" @('status', '--data-dir', (Join-Path $work 'msi-data'))
        Check ($code -eq 3) "MSI: installed wren-cli runs ($code)"
        if ($ExpectSigned) { Test-Signed $Msi; Test-Signed "$programDir\wren.exe"; Test-Signed "$programDir\bin\wren-cli.exe" }
        $log = Join-Path $work 'msi-uninstall.log'
        Check ((Invoke-Exe 'msiexec.exe' "/x `"$Msi`" /qn /norestart /l*v `"$log`"") -eq 0) "MSI uninstalled (log $log)"
        Check (-not (Test-Path "$programDir\wren.exe")) 'MSI: files removed'
        $restored = Get-RawPath 'Machine'
        Check ($restored.Text -ceq $machineTest.Text -and $restored.Kind -eq 'ExpandString') "MSI: system PATH exactly as before`n          got: $($restored.Text)"
        Set-RawPath 'Machine' $machineBase
    }
} finally {
    Stop-Wren $defaultDir
    Set-RawPath 'User' $originalUser
    [Environment]::SetEnvironmentVariable('WREN_TEST_HOME', $originalHome, 'User')
    if ($Msi -and $originalMachine) { Set-RawPath 'Machine' $originalMachine }
}

Write-Host ""
Write-Host "$passes checks passed, $($failures.Count) failed."
if ($failures.Count) {
    $failures | ForEach-Object { Write-Host "  FAIL  $_" -ForegroundColor Red }
    exit 1
}
# Explicitly: some checks run programs expected to fail (`wren-cli status` exits 3), and a
# caller such as GitHub's pwsh step would otherwise exit with that last code.
exit 0
