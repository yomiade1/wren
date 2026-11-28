param([string]$Compiler = $env:WREN_CSC)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$run = Join-Path $root ('.test-output/regression-' + [Guid]::NewGuid().ToString('N'))
$build = Join-Path $run 'build'
& (Join-Path $root 'build-all.ps1') -Compiler $Compiler -OutputDirectory $build
$fx = Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319'
if (-not $Compiler) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $installation = & $vswhere -latest -products '*' -requires Microsoft.Component.MSBuild -property installationPath
    $Compiler = Join-Path $installation 'MSBuild/Current/Bin/Roslyn/csc.exe'
}
$references = @('System.dll','System.Core.dll','System.Drawing.dll','System.Windows.Forms.dll','System.Web.Extensions.dll') | ForEach-Object { '/r:' + (Join-Path $fx $_) }
$references += @('UIAutomationClient.dll','UIAutomationTypes.dll','WindowsBase.dll') | ForEach-Object { '/r:' + (Join-Path $fx ('WPF/' + $_)) }
$references += '/r:' + (Join-Path $env:WINDIR 'Microsoft.NET/assembly/GAC_MSIL/System.Speech/v4.0_4.0.0.0__31bf3856ad364e35/System.Speech.dll')
$common = @('CoreModels.cs','FormattingEngine.cs','NativeServices.cs','RuntimeServices.cs','CliProgram.cs') | ForEach-Object { Join-Path $root ('native-win/' + $_) }
& $Compiler /nologo /target:exe /platform:x64 /main:RegressionTests "/out:$run/RegressionTests.exe" @references @common (Join-Path $root 'tests/RegressionTests.cs')
if ($LASTEXITCODE -ne 0) { throw 'Regression test compilation failed.' }
& (Join-Path $run 'RegressionTests.exe') (Join-Path $run 'data')
if ($LASTEXITCODE -ne 0) { throw 'Regression tests failed.' }
function Run-Setup([string]$Directory, [switch]$Uninstall, [int]$Expected = 0) {
    $arguments = '--silent --no-launch --no-integrations --dir "' + $Directory + '"'
    if ($Uninstall) { $arguments += ' --uninstall' }
    $process = Start-Process -FilePath (Join-Path $build 'Wren-Setup-1.7.5.exe') -ArgumentList $arguments -PassThru -WindowStyle Hidden
    if (-not $process.WaitForExit(15000)) { $process.Kill(); throw 'Owned installer test exceeded 15 seconds.' }
    if ($process.ExitCode -ne $Expected) { throw "Installer returned $($process.ExitCode), expected $Expected." }
}
# Real packaged installer exercises extraction, custom paths, rollback, ownership and retry.
# --no-integrations ensures tests never edit the user's registry, PATH or shortcuts.
$install = Join-Path $run 'custom install'
Run-Setup $install
if ((Get-FileHash (Join-Path $install 'bin/wren.exe')).Hash -ne (Get-FileHash (Join-Path $build 'bin/wren.exe')).Hash) { throw 'CLI installer payload mismatch.' }
if ((Get-FileHash (Join-Path $install 'Wren.exe')).Hash -ne (Get-FileHash (Join-Path $build 'Wren.exe')).Hash) { throw 'GUI installer payload mismatch.' }
Write-Host 'PASS packaged installer extracts distinct exact payloads'
$lock = [IO.File]::Open((Join-Path $install 'bin/wren.exe'), [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
try { Run-Setup $install -Expected 1 } finally { $lock.Dispose() }
if ((Get-FileHash (Join-Path $install 'Wren.exe')).Hash -ne (Get-FileHash (Join-Path $build 'Wren.exe')).Hash) { throw 'Upgrade rollback did not restore GUI.' }
Write-Host 'PASS locked upgrade rolls back completed child replacements'
Run-Setup $install
Write-Host 'PASS installation retry and idempotent upgrade'
$cli = Join-Path $install 'bin/wren.exe'
$original = [IO.File]::ReadAllBytes($cli)
[IO.File]::WriteAllText($cli, 'changed by user')
Run-Setup $install -Uninstall -Expected 1
if (-not (Test-Path -LiteralPath (Join-Path $install 'Wren.exe'))) { throw 'Ownership failure removed other payloads.' }
[IO.File]::WriteAllBytes($cli, $original)
Write-Host 'PASS uninstall preserves modified payloads and supports repair'
$foreign = Join-Path $install 'personal.txt'
[IO.File]::WriteAllText($foreign, 'preserve')
Run-Setup $install -Uninstall
if ((Test-Path -LiteralPath $cli) -or (Test-Path -LiteralPath (Join-Path $install 'Wren.exe')) -or (Test-Path -LiteralPath (Join-Path $install 'Uninstall-Wren.exe')) -or -not (Test-Path -LiteralPath $foreign)) { throw 'Uninstall ownership failure.' }
Write-Host 'PASS custom-directory uninstall removes owned files and preserves unrelated files'
$selfInstall = Join-Path $run 'installed uninstaller test'
Run-Setup $selfInstall
$launcher = Start-Process -FilePath (Join-Path $selfInstall 'Uninstall-Wren.exe') -ArgumentList '--silent --uninstall --no-integrations' -PassThru -WindowStyle Hidden
if (-not $launcher.WaitForExit(15000)) { $launcher.Kill(); throw 'Owned uninstall launcher exceeded 15 seconds.' }
$deadline = [DateTime]::UtcNow.AddSeconds(15)
while ((Test-Path -LiteralPath (Join-Path $selfInstall 'wren-install.json')) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 100 }
if (Test-Path -LiteralPath $selfInstall) { throw 'Installed uninstaller helper did not finish removal.' }
Write-Host 'PASS installed uninstaller waits for its launcher and removes its installed executable'
# Run the compiled CLI itself against an invalid data location. This previously crashed the runtime.
$badStorage = Join-Path $run 'storage-is-a-file'
[IO.File]::WriteAllText($badStorage, 'file')
& (Join-Path $build 'bin/wren.exe') transcribe (Join-Path $run 'data/silence.wav') --data-dir $badStorage
if ($LASTEXITCODE -ne 1) { throw 'CLI storage failure must return exit 1.' }
Write-Host 'PASS packaged CLI reports storage failure without an unhandled exception'
Write-Host "All regression checks passed. Artifacts: $run"
# CI shells inspect LASTEXITCODE after this script; the last CLI test intentionally returned 1.
exit 0
