<#
.SYNOPSIS
  Measures Wren's performance budgets on this PC: time to ready, idle CPU, memory, and how
  fast the speech engine turns a recording into text.

.DESCRIPTION
  Starts the given wren.exe with a throwaway data folder (your own settings and history are
  not touched), in the tray without its window, and measures:

    1. Start to ready: from starting the process to the log line "dictation ready" (speech
       model verified and loaded, keyboard hook installed).
    2. Idle CPU: processor time used by wren.exe and by the WebView2 processes it started,
       over -IdleSeconds, after a settling pause. As a percentage of one processor core.
    3. Memory: private bytes and working set of wren.exe, and of its WebView2 processes.
    4. Engine speed: wren-cli transcribing a recording (model load included each time), as
       seconds of work per second of audio.

  It presses no keys and records nothing from the microphone, and the copy of Wren it starts
  has F13 as its dictation key (a key no keyboard has), so it never reacts to your typing. "Time from letting go of the
  key to text" needs real speech: dictate with Wren running, then read the "recognised" and
  "insertion finished" lines in the log (docs/validation.md says how).

  Run from the repo root after scripts\build-installer.ps1 (or `cargo build --release`):
    powershell -ExecutionPolicy Bypass -File scripts\measure-performance.ps1
#>
param(
    [string] $Exe = 'target\release\wren.exe',
    [string] $Cli = 'target\release\wren-cli.exe',
    [string] $Wav = '.deps\models\parakeet-tdt-110m-en\test_wavs\0.wav',
    [int] $IdleSeconds = 120,
    [int] $Starts = 3
)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path; $Cli = (Resolve-Path $Cli).Path; $Wav = (Resolve-Path $Wav).Path

# wren.exe and every process below it (WebView2's browser, renderer and GPU processes).
function Get-Tree([int] $RootId) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name
    $ids = New-Object System.Collections.Generic.List[int]; $ids.Add($RootId)
    for ($i = 0; $i -lt $ids.Count; $i++) {
        foreach ($p in $all) { if ($p.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
    }
    return $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
}
function Start-Wren([string] $Data) {
    $started = Get-Date
    $p = Start-Process -FilePath $Exe -ArgumentList '--data-dir', $Data, '--background' -PassThru
    for ($i = 0; $i -lt 600; $i++) {
        Start-Sleep -Milliseconds 100
        $hit = Get-ChildItem (Join-Path $Data 'logs') -ErrorAction SilentlyContinue |
            Select-String -Pattern 'dictation ready' -SimpleMatch | Select-Object -First 1
        if ($hit) { return @{ Process = $p; ReadySeconds = ((Get-Date) - $started).TotalSeconds } }
        if ($p.HasExited) { throw "wren.exe exited with code $($p.ExitCode) before it was ready" }
    }
    Stop-Process $p -Force; throw 'Wren was not ready after 60 s'
}
function New-Data {
    $d = Join-Path $env:TEMP ('wren-perf-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $d | Out-Null
    # Written without a byte-order mark (Windows PowerShell's Set-Content would add one).
    [IO.File]::WriteAllText((Join-Path $d 'settings.json'), '{ "settings": { "general": { "setup_completed": true }, "dictation": { "shortcut_key": "f13" } } }', (New-Object Text.UTF8Encoding $false))
    return $d
}

$os = Get-CimInstance Win32_OperatingSystem; $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
Write-Output ("PC: {0} build {1}; {2}; {3} logical processors; {4:n0} GB RAM" -f $os.Caption, $os.BuildNumber, $cpu.Name.Trim(), $cpu.NumberOfLogicalProcessors, ($os.TotalVisibleMemorySize / 1MB))
Write-Output ("wren.exe: {0} ({1:n1} MB, built {2:u})" -f $Exe, ((Get-Item $Exe).Length / 1MB), (Get-Item $Exe).LastWriteTime)

# 1. Start to ready. The first start after a build also pays for Windows reading the files.
$ready = @()
for ($n = 1; $n -le $Starts; $n++) {
    $data = New-Data
    $w = Start-Wren $data
    $ready += $w.ReadySeconds
    if ($n -lt $Starts) { Stop-Process $w.Process -Force; Start-Sleep -Seconds 2; Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue }
}
Write-Output ("Start to ready: {0} s (each start, first to last)" -f (($ready | ForEach-Object { '{0:n1}' -f $_ }) -join ', '))

# 2 and 3. Idle CPU and memory, on the last copy started, in the tray with no window shown.
try {
    Start-Sleep -Seconds 30
    $before = Get-Tree $w.Process.Id | ForEach-Object { @{ Id = $_.Id; Name = $_.ProcessName; Cpu = $_.TotalProcessorTime.TotalSeconds } }
    $t0 = Get-Date
    Start-Sleep -Seconds $IdleSeconds
    $elapsed = ((Get-Date) - $t0).TotalSeconds
    $after = Get-Tree $w.Process.Id
    $wrenCpu = 0.0; $viewCpu = 0.0
    foreach ($p in $after) {
        $b = $before | Where-Object { $_.Id -eq $p.Id }
        if (-not $b) { continue }
        $delta = $p.TotalProcessorTime.TotalSeconds - $b.Cpu
        if ($p.Id -eq $w.Process.Id) { $wrenCpu += $delta } else { $viewCpu += $delta }
    }
    Write-Output ("Idle CPU over {0:n0} s: wren.exe {1:n3}% of one core, WebView2 processes {2:n3}%" -f $elapsed, (100 * $wrenCpu / $elapsed), (100 * $viewCpu / $elapsed))
    $main = $after | Where-Object { $_.Id -eq $w.Process.Id }
    $views = $after | Where-Object { $_.Id -ne $w.Process.Id }
    Write-Output ("Memory, wren.exe: {0:n0} MB private, {1:n0} MB working set; {2} threads; {3} handles" -f ($main.PrivateMemorySize64 / 1MB), ($main.WorkingSet64 / 1MB), $main.Threads.Count, $main.HandleCount)
    Write-Output ("Memory, {0} WebView2 processes: {1:n0} MB private, {2:n0} MB working set" -f @($views).Count, ((($views | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB), ((($views | Measure-Object WorkingSet64 -Sum).Sum) / 1MB))
} finally {
    if (-not $w.Process.HasExited) { Stop-Process $w.Process -Force }
    Start-Sleep -Seconds 2
    Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
}

# 4. Engine speed through the command line (loads and verifies the model each time).
$bytes = [IO.File]::ReadAllBytes($Wav)
$rate = [BitConverter]::ToInt32($bytes, 28)   # average bytes per second, PCM header
$audio = ($bytes.Length - 44) / $rate
$out = Join-Path $env:TEMP ('wren-perf-out-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $out | Out-Null
$data = New-Data
try {
    $times = @()
    for ($n = 1; $n -le 3; $n++) {
        $sw = [Diagnostics.Stopwatch]::StartNew()
        & $Cli --data-dir $data transcribe --txt --force --out-dir $out -q $Wav | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "wren-cli exited with $LASTEXITCODE" }
        $times += $sw.Elapsed.TotalSeconds
        Remove-Item (Join-Path $out '*') -Force -ErrorAction SilentlyContinue
    }
    Write-Output ("Engine: {0:n1} s of audio transcribed by wren-cli in {1} s (model load included)" -f $audio, (($times | ForEach-Object { '{0:n2}' -f $_ }) -join ', '))
} finally {
    Remove-Item -Recurse -Force $out, $data -ErrorAction SilentlyContinue
}
