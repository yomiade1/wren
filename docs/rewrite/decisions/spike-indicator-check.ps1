# Spike B harness: proves the Tauri indicator window is top-most, never takes focus (on show
# or on click), sits on the focused window's monitor and is visible to UI Automation (what
# Narrator reads). Run from the repo root in Windows PowerShell:
#   powershell -ExecutionPolicy Bypass -File docs\rewrite\decisions\spike-indicator-check.ps1
# It opens a throwaway text window, starts the spike example, clicks the indicator and prints PASS/FAIL lines.
param([string]$Exe = 'target\debug\examples\spike_indicator.exe')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class SpikeW {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out int p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint f, UIntPtr e);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
'@
$results = New-Object System.Collections.Generic.List[string]
function Check([string]$Name, [bool]$Ok, [string]$Detail = '') {
  $line = ('{0} {1} {2}' -f ($(if ($Ok) { 'PASS' } else { 'FAIL' }), $Name, $Detail)).Trim()
  $results.Add($line); Write-Output $line
}
function Click-At([int]$x, [int]$y) {
  [void][SpikeW]::SetCursorPos($x, $y)
  [SpikeW]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero); [SpikeW]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
}
# A real click is the one way to move focus that Windows never blocks for a background script.
function Focus-Window([IntPtr]$h) {
  [void][SpikeW]::SetForegroundWindow($h)
  $wr = New-Object SpikeW+RECT; [void][SpikeW]::GetWindowRect($h, [ref]$wr)
  Click-At ([int](($wr.L + $wr.R) / 2)) ([int](($wr.T + $wr.B) / 2))
}

# 1. Another app in front: a throwaway text-box window owned by this script (not the user's
#    Notepad, which may hold unsaved work). "$targetHwnd" below is that window.
$title = 'Wren spike target ' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
$formScript = "Add-Type -AssemblyName System.Windows.Forms; `$f = New-Object Windows.Forms.Form; `$f.Text = '$title'; `$f.Width = 600; `$f.Height = 300; `$t = New-Object Windows.Forms.TextBox; `$t.Multiline = `$true; `$t.Dock = 'Fill'; `$f.Controls.Add(`$t); [void]`$f.ShowDialog()"
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($formScript))
$target = Start-Process powershell.exe -ArgumentList '-NoProfile', '-EncodedCommand', $encoded -PassThru
$targetHwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 60 -and $targetHwnd -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $target.Refresh(); $targetHwnd = $target.MainWindowHandle }
if ($targetHwnd -eq [IntPtr]::Zero) { Stop-Process $target -Force; throw 'target window not found' }

# 2. Start the spike; it shows the indicator 3 s later. Focus the target after the spike has
#    started (Wren is already running when the indicator appears in real use).
$out = [IO.Path]::GetTempFileName()
$spike = Start-Process -FilePath $Exe -ArgumentList '20' -RedirectStandardOutput $out -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 1500
Focus-Window $targetHwnd; Start-Sleep -Milliseconds 400
$fgPid = 0; [void][SpikeW]::GetWindowThreadProcessId([SpikeW]::GetForegroundWindow(), [ref]$fgPid)
Write-Output ("INFO target-is-foreground={0} (other activity on the desktop can move focus; the checks below do not depend on it)" -f ([SpikeW]::GetForegroundWindow() -eq $targetHwnd))
function Is-Spike([IntPtr]$h) { $p = 0; [void][SpikeW]::GetWindowThreadProcessId($h, [ref]$p); return ($p -eq $spike.Id) }
$shown = $null
for ($i = 0; $i -lt 120 -and -not $shown; $i++) { Start-Sleep -Milliseconds 250; $shown = Select-String -Path $out -Pattern '^SPIKE shown' | Select-Object -First 1 }
if (-not $shown) { Stop-Process $spike -Force; throw 'indicator never shown' }
$line = $shown.Line; Write-Output $line
$kv = @{}; foreach ($m in [regex]::Matches($line, '(\w+)=(\S+)')) { $kv[$m.Groups[1].Value] = $m.Groups[2].Value }
$hwnd = [IntPtr][long]$kv['hwnd']
# The spike reads the foreground window just before show() and 300 ms after it.
Check 'show-keeps-focus' ($kv['foreground_after'] -eq $kv['foreground_before'] -and -not (Is-Spike ([IntPtr][long]$kv['foreground_after']))) "before=$($kv['foreground_before']) after=$($kv['foreground_after'])"
Check 'topmost' ($kv['topmost'] -eq 'true')
Check 'noactivate-style' ($kv['noactivate'] -eq 'true')

$r = New-Object SpikeW+RECT; [void][SpikeW]::GetWindowRect($hwnd, [ref]$r)
$wa = $kv['work_area'].Split(',') | ForEach-Object { [int]$_ }
Check 'on-target-monitor' ($r.L -ge $wa[0] -and $r.R -le $wa[2] -and $r.T -ge $wa[1] -and $r.B -le $wa[3]) "rect=$($r.L),$($r.T),$($r.R),$($r.B) work_area=$($kv['work_area'])"

# 3. Click the middle of the indicator; the indicator must not become the foreground window.
$beforeClick = [SpikeW]::GetForegroundWindow()
Click-At ([int]((($r.L + $r.R) / 2))) ([int]((($r.T + $r.B) / 2)))
Start-Sleep -Milliseconds 700
$afterClick = [SpikeW]::GetForegroundWindow()
Check 'click-keeps-focus' (-not (Is-Spike $afterClick)) "before=$([long]$beforeClick) after=$([long]$afterClick) unchanged=$($beforeClick -eq $afterClick)"

# 4. UI Automation: the window is reachable from the desktop root and its status text is readable.
$cond = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::NativeWindowHandleProperty, [int]$hwnd)
$top = [Windows.Automation.AutomationElement]::RootElement.FindFirst([Windows.Automation.TreeScope]::Children, $cond)
Check 'uia-top-level-visible' ($null -ne $top) $(if ($top) { "name='$($top.Current.Name)'" })
$states = 'Listening', 'Transcribing', 'Inserted', 'Nothing heard'
function Read-State {
  for ($i = 0; $i -lt 12; $i++) {
    $all = [Windows.Automation.AutomationElement]::FromHandle($hwnd).FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    foreach ($e in $all) { if ($states -contains $e.Current.Name) { return [pscustomobject]@{ Name = $e.Current.Name; ControlType = $e.Current.ControlType } } }
    Start-Sleep -Milliseconds 250
  }
  return $null
}
$first = Read-State
Check 'uia-status-text' ($null -ne $first) $(if ($first) { "name='$($first.Name)' type=$($first.ControlType.ProgrammaticName)" })
$second = $null
for ($i = 0; $i -lt 10 -and $first; $i++) { Start-Sleep -Milliseconds 500; $second = Read-State; if ($second -and $second.Name -ne $first.Name) { break } }
Check 'uia-status-updates' ($first -and $second -and $first.Name -ne $second.Name) $(if ($second) { "now='$($second.Name)'" })

# 5. The indicator never held focus during the run.
$spike.WaitForExit(30000) | Out-Null
$done = Select-String -Path $out -Pattern '^SPIKE done' | Select-Object -First 1
if ($done) { Write-Output $done.Line }
$endFg = if ($done -and $done.Line -match 'foreground_end=(\d+)') { [IntPtr][long]$Matches[1] } else { [IntPtr]::Zero }
Check 'not-foreground-at-end' ($done -and $endFg -ne $hwnd) "foreground_end=$([long]$endFg)"
Remove-Item $out -ErrorAction SilentlyContinue
Stop-Process $target -Force -ErrorAction SilentlyContinue
$failed = @($results | Where-Object { $_ -like 'FAIL*' }).Count
Write-Output ("{0} checks, {1} failed" -f $results.Count, $failed)
exit $failed
