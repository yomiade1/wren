<#
.SYNOPSIS
  Soak test for the dictation key: presses and releases it every few seconds for hours and
  watches that Wren keeps answering and does not grow.

.DESCRIPTION
  Starts the given wren.exe with a throwaway data folder (your own settings and history are
  not touched, and its dictation key is F13, a key no keyboard has, so this copy of Wren never
  reacts to your own typing) and opens a throwaway text window. Every -EverySeconds it holds
  F13 for -HoldSeconds with an injected key press and lets go, then checks with `wren-cli status`
  that Wren listened while the key was down and came back to idle afterwards. Every tenth
  round it writes down memory, handles and threads of wren.exe and of its WebView2
  processes. At the end it prints a summary and exits 1 if a check failed.

  It only presses the key while its own text window is in front. If you use the PC during
  the run, that round is skipped and counted, so nothing is ever dictated into your apps.

  In a quiet room every round ends as "Didn't catch anything" (microphone, engine and
  indicator are exercised; nothing is pasted). To exercise recognition and pasting too, pass
  -PlayWav with a speech recording and let the microphone hear the speakers: the text is
  then pasted into the throwaway window.

  The whole point is a long run: leave the PC alone, for example overnight.
    powershell -ExecutionPolicy Bypass -File scripts\soak.ps1 -Hours 8
  A short run to see that it works:
    powershell -ExecutionPolicy Bypass -File scripts\soak.ps1 -Minutes 10 -EverySeconds 10

.PARAMETER Report
  Where the measurements go (CSV). Default: wren-soak-<time>.csv in %TEMP%.
#>
param(
    [string] $Exe = 'target\release\wren.exe',
    [string] $Cli = 'target\release\wren-cli.exe',
    [double] $Hours = 8,
    [double] $Minutes = 0,
    [int] $EverySeconds = 20,
    [double] $HoldSeconds = 1.5,
    [string] $PlayWav,
    # The run only brings its window back to the front after the PC has been left alone this long.
    [int] $TakeFocusAfterIdleSeconds = 60,
    [string] $Report = (Join-Path $env:TEMP ('wren-soak-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.csv'))
)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path; $Cli = (Resolve-Path $Cli).Path
if ($PlayWav) { $PlayWav = (Resolve-Path $PlayWav).Path }
$duration = if ($Minutes -gt 0) { [TimeSpan]::FromMinutes($Minutes) } else { [TimeSpan]::FromHours($Hours) }
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class SoakW {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out int p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [StructLayout(LayoutKind.Sequential)] struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LII l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public static double IdleSeconds() { LII l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return unchecked((uint)Environment.TickCount - l.t) / 1000.0; }
}
'@
$VK_F13 = 0x7C; $KEYUP = 0x2
function Key-Down { [SoakW]::keybd_event($VK_F13, 0x64, 0, [UIntPtr]::Zero) }
function Key-Up { [SoakW]::keybd_event($VK_F13, 0x64, $KEYUP, [UIntPtr]::Zero) }
function Owner([IntPtr] $h) { $p = 0; [void][SoakW]::GetWindowThreadProcessId($h, [ref]$p); return $p }
function Get-Tree([int] $RootId) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
    $ids = New-Object System.Collections.Generic.List[int]; $ids.Add($RootId)
    for ($i = 0; $i -lt $ids.Count; $i++) {
        foreach ($p in $all) { if ($p.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
    }
    return $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
}

$data = Join-Path $env:TEMP ('wren-soak-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $data | Out-Null
# Setup done, plain hold mode, no start and stop sounds (it runs for hours), nothing kept.
# Written without a byte-order mark (Windows PowerShell's Set-Content would add one).
[IO.File]::WriteAllText((Join-Path $data 'settings.json'), '{ "settings": { "general": { "setup_completed": true }, "dictation": { "shortcut_key": "f13", "shortcut_mode": "hold", "sound_cues": false }, "privacy": { "keep_history": false } } }', (New-Object Text.UTF8Encoding $false))
function Status { $o = & $Cli --data-dir $data status 2>&1 | Out-String; return $o }
function Log-Count([string] $Text) {
    return @(Get-ChildItem (Join-Path $data 'logs') -ErrorAction SilentlyContinue | Select-String -Pattern $Text -SimpleMatch).Count
}

$title = 'Wren soak target ' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
$formScript = "Add-Type -AssemblyName System.Windows.Forms; `$f = New-Object Windows.Forms.Form; `$f.Text = '$title'; `$f.Width = 600; `$f.Height = 300; `$t = New-Object Windows.Forms.TextBox; `$t.Multiline = `$true; `$t.ScrollBars = 'Vertical'; `$t.Dock = 'Fill'; `$f.Controls.Add(`$t); [void]`$f.ShowDialog()"
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($formScript))
$target = Start-Process powershell.exe -ArgumentList '-NoProfile', '-EncodedCommand', $encoded -PassThru
$wren = Start-Process -FilePath $Exe -ArgumentList '--data-dir', $data, '--background' -PassThru
$player = if ($PlayWav) { New-Object System.Media.SoundPlayer $PlayWav } else { $null }

$rounds = 0; $listened = 0; $returned = 0; $skipped = 0; $failures = New-Object System.Collections.Generic.List[string]
$samples = New-Object System.Collections.Generic.List[object]
function Sample {
    $tree = @(Get-Tree $wren.Id); $main = $tree | Where-Object { $_.Id -eq $wren.Id }; $views = @($tree | Where-Object { $_.Id -ne $wren.Id })
    $row = [pscustomobject]@{
        Time = (Get-Date -Format 's'); Round = $rounds
        WrenPrivateMB = [math]::Round($main.PrivateMemorySize64 / 1MB, 1); WrenWorkingSetMB = [math]::Round($main.WorkingSet64 / 1MB, 1)
        WrenHandles = $main.HandleCount; WrenThreads = $main.Threads.Count; WrenCpuSeconds = [math]::Round($main.TotalProcessorTime.TotalSeconds, 1)
        WebViewPrivateMB = [math]::Round((($views | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB, 1); WebViewProcesses = $views.Count
        HookReinstalls = (Log-Count 'installed again'); Skipped = $skipped
    }
    $samples.Add($row); $row | Export-Csv -Path $Report -Append -NoTypeInformation
    Write-Output ("round {0}: wren {1} MB private, {2} handles, {3} threads; WebView2 {4} MB; hook put back {5} time(s); skipped {6}" -f $rounds, $row.WrenPrivateMB, $row.WrenHandles, $row.WrenThreads, $row.WebViewPrivateMB, $row.HookReinstalls, $skipped)
}
try {
    $ready = $false
    for ($i = 0; $i -lt 240 -and -not $ready; $i++) { Start-Sleep -Milliseconds 500; $ready = (Log-Count 'dictation ready') -gt 0 }
    if (-not $ready) { throw "Wren did not become ready (log in $data\logs)" }
    $target.Refresh(); for ($i = 0; $i -lt 40 -and $target.MainWindowHandle -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $target.Refresh() }
    $hwnd = $target.MainWindowHandle
    if ($hwnd -eq [IntPtr]::Zero) { throw 'the text window did not open' }
    Write-Output "Soak for $duration, a press every $EverySeconds s. Measurements: $Report"
    Start-Sleep -Seconds 20   # let start-up work finish before the first measurement
    Sample
    $end = (Get-Date) + $duration
    while ((Get-Date) -lt $end) {
        if ($wren.HasExited) { $failures.Add("wren.exe exited with code $($wren.ExitCode) in round $rounds"); break }
        $roundStart = Get-Date
        # Only ever press the key with our own window in front. Someone at the PC: skip.
        if ([SoakW]::GetForegroundWindow() -ne $hwnd) {
            if ([SoakW]::IdleSeconds() -ge $TakeFocusAfterIdleSeconds) {
                [void][SoakW]::SetForegroundWindow($hwnd)
                $r = New-Object SoakW+RECT; [void][SoakW]::GetWindowRect($hwnd, [ref]$r)
                [void][SoakW]::SetCursorPos([int](($r.L + $r.R) / 2), [int](($r.T + $r.B) / 2))
                [SoakW]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero); [SoakW]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 400
            }
        }
        if ([SoakW]::GetForegroundWindow() -ne $hwnd) { $skipped++ }
        else {
            $rounds++
            try {
                Key-Down
                if ($player) { $player.Play() }
                Start-Sleep -Milliseconds ([int]($HoldSeconds * 1000 / 2))
                $during = Status
                Start-Sleep -Milliseconds ([int]($HoldSeconds * 1000 / 2))
            } finally { Key-Up }
            if ($during -match 'state: listening') { $listened++ } else { $failures.Add("round ${rounds}: not listening while the key was down: $($during.Trim() -replace '\s+', ' ')") }
            # Back to idle (or showing a result, which a new press may start from) within 15 s.
            $back = $false
            for ($i = 0; $i -lt 60 -and -not $back; $i++) {
                Start-Sleep -Milliseconds 250
                $after = Status
                $back = $after -match 'state: (idle|inserted|failed)'
            }
            if ($back) { $returned++ } else { $failures.Add("round ${rounds}: still busy 15 s after letting go: $($after.Trim() -replace '\s+', ' ')") }
            if ($rounds % 10 -eq 0) { Sample }
            if ($failures.Count -ge 20) { $failures.Add('stopping: 20 failures'); break }
        }
        $left = $EverySeconds - ((Get-Date) - $roundStart).TotalSeconds
        if ($left -gt 0) { Start-Sleep -Milliseconds ([int]($left * 1000)) }
    }
    Sample
} finally {
    Key-Up
    if ($player) { $player.Stop() }
    $recognised = Log-Count '"recognised"'; if ($recognised -eq 0) { $recognised = Log-Count ' recognised' }
    $warnings = @(Get-ChildItem (Join-Path $data 'logs') -ErrorAction SilentlyContinue | Select-String -Pattern ' WARN | ERROR ')
    if (-not $wren.HasExited) { Stop-Process $wren -Force }
    if (-not $target.HasExited) { Stop-Process $target -Force }
}

Write-Output ''
Write-Output "Rounds: $rounds (skipped because the PC was in use: $skipped)"
Write-Output "Listened while the key was down: $listened of $rounds"
Write-Output "Back to rest after letting go:   $returned of $rounds"
Write-Output "Recordings that reached the speech engine: $recognised"
if ($samples.Count -ge 2) {
    $first = $samples[0]; $last = $samples[$samples.Count - 1]
    Write-Output ("wren.exe private memory: {0} MB at the start, {1} MB at the end; handles {2} to {3}; threads {4} to {5}" -f $first.WrenPrivateMB, $last.WrenPrivateMB, $first.WrenHandles, $last.WrenHandles, $first.WrenThreads, $last.WrenThreads)
    Write-Output ("WebView2 private memory: {0} MB at the start, {1} MB at the end" -f $first.WebViewPrivateMB, $last.WebViewPrivateMB)
    Write-Output ("Keyboard hook put back by the watchdog: {0} time(s)" -f $last.HookReinstalls)
    # Growth that does not level off is the thing to look for in the CSV; these are coarse stops.
    if ($last.WrenHandles - $first.WrenHandles -gt 200) { $failures.Add("handles grew from $($first.WrenHandles) to $($last.WrenHandles)") }
    if ($last.WrenThreads - $first.WrenThreads -gt 20) { $failures.Add("threads grew from $($first.WrenThreads) to $($last.WrenThreads)") }
    if ($last.WrenPrivateMB - $first.WrenPrivateMB -gt 150) { $failures.Add("wren.exe private memory grew from $($first.WrenPrivateMB) to $($last.WrenPrivateMB) MB") }
}
Write-Output ("Warnings and errors in Wren's log: {0}" -f $warnings.Count)
$warnings | Select-Object -First 10 | ForEach-Object { Write-Output ('  ' + $_.Line) }
Write-Output "Wren's log and settings for this run: $data (delete it when you have looked)"
if ($rounds -eq 0) { $failures.Add('no round ran: the text window was never in front') }
if ($failures.Count -gt 0) { Write-Output ''; Write-Output 'FAILED:'; $failures | ForEach-Object { Write-Output "  $_" }; exit 1 }
Write-Output 'All checks passed'; exit 0
