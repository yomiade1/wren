# M4 check: drives the real recording indicator through every state with `wren.exe --hud-demo`
# and checks, on this PC, what an agent can check without ears or eyes:
#   - showing never takes focus from the app in front; the window is top-most and never activated;
#   - it sits inside the work area of the focused window's monitor;
#   - a click on the indicator leaves focus where it was, and a click on a button reaches Wren;
#   - review takes focus into its text box, accepts typing and Enter, and gives focus back;
#   - inserted and "nothing heard" hide by themselves; every state's sentence is readable by
#     UI Automation (what Narrator reads).
# Run from the repo root in Windows PowerShell after `npm --prefix ui run build` and
# `cargo build -p wren-app`:
#   powershell -ExecutionPolicy Bypass -File docs\rewrite\checklists\m4-indicator-check.ps1
# Keep hands off the keyboard and mouse for the ~40 s it runs. It opens its own throwaway text
# window (never your apps) and types only into Wren's indicator.
# -Screen 2 puts the throwaway target window on the second monitor (numbered as in
# [Windows.Forms.Screen]::AllScreens, 1-based); the indicator must follow it.
param([string]$Exe = 'target\debug\wren.exe', [int]$Screen = 1)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class HudW {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out int p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
'@
$results = New-Object System.Collections.Generic.List[string]
function Check([string]$Name, [bool]$Ok, [string]$Detail = '') {
  $line = ('{0} {1} {2}' -f ($(if ($Ok) { 'PASS' } else { 'FAIL' }), $Name, $Detail)).Trim()
  $results.Add($line); Write-Output $line
}
function Click-At([int]$x, [int]$y) {
  [void][HudW]::SetCursorPos($x, $y)
  [HudW]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero); [HudW]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
}
function Focus-Window([IntPtr]$h) {
  [void][HudW]::SetForegroundWindow($h)
  $wr = New-Object HudW+RECT; [void][HudW]::GetWindowRect($h, [ref]$wr)
  Click-At ([int](($wr.L + $wr.R) / 2)) ([int](($wr.T + $wr.B) / 2))
}

# Throwaway target app with a text box, owned by this script.
$title = 'Wren M4 target ' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
$formScript = "Add-Type -AssemblyName System.Windows.Forms; `$f = New-Object Windows.Forms.Form; `$f.Text = '$title'; `$f.Width = 700; `$f.Height = 400; `$s = [Windows.Forms.Screen]::AllScreens[$($Screen - 1)].WorkingArea; `$f.StartPosition = 'Manual'; `$f.Location = New-Object Drawing.Point((`$s.X + 80), (`$s.Y + 200)); `$t = New-Object Windows.Forms.TextBox; `$t.Multiline = `$true; `$t.Dock = 'Fill'; `$f.Controls.Add(`$t); [void]`$f.ShowDialog()"
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($formScript))
$target = Start-Process powershell.exe -ArgumentList '-NoProfile', '-EncodedCommand', $encoded -PassThru
$targetHwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 60 -and $targetHwnd -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $target.Refresh(); $targetHwnd = $target.MainWindowHandle }
if ($targetHwnd -eq [IntPtr]::Zero) { Stop-Process $target -Force; throw 'target window not found' }

$out = [IO.Path]::GetTempFileName()
$data = Join-Path $env:TEMP ('wren-m4-check-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
$wren = Start-Process -FilePath $Exe -ArgumentList '--data-dir', $data, '--hud-demo' -RedirectStandardOutput $out -PassThru
Start-Sleep -Milliseconds 1500
Focus-Window $targetHwnd; Start-Sleep -Milliseconds 400
Write-Output ("INFO target-is-foreground={0}" -f ([HudW]::GetForegroundWindow() -eq $targetHwnd))

function Wait-Line([string]$Pattern, [int]$Seconds = 10) {
  for ($i = 0; $i -lt $Seconds * 10; $i++) {
    $hit = Select-String -Path $out -Pattern $Pattern | Select-Object -First 1
    if ($hit) { return $hit.Line }
    Start-Sleep -Milliseconds 100
  }
  return $null
}
function Values([string]$line) { $kv = @{}; foreach ($m in [regex]::Matches($line, '(\w+)=(\S+)')) { $kv[$m.Groups[1].Value] = $m.Groups[2].Value }; return $kv }
function Is-Wren([IntPtr]$h) { $p = 0; [void][HudW]::GetWindowThreadProcessId($h, [ref]$p); return ($p -eq $wren.Id) }

# 1. Listening: shown without taking focus, top-most, never activated, on the right monitor.
$visible = Wait-Line '^HUD visible' 15
if (-not $visible) { Stop-Process $wren -Force; Stop-Process $target -Force; throw 'indicator never shown' }
Write-Output $visible
$kv = Values $visible
$hwnd = [IntPtr][long]$kv['hwnd']
Check 'show-keeps-focus' (-not (Is-Wren ([IntPtr][long]$kv['foreground']))) "foreground=$($kv['foreground'])"
Check 'topmost' ($kv['topmost'] -eq 'true')
Check 'noactivate-style' ($kv['noactivate'] -eq 'true')
$r = $kv['rect'].Split(',') | ForEach-Object { [int]$_ }
$w = $kv['work'].Split(',') | ForEach-Object { [int]$_ }
Check 'inside-work-area' ($r[0] -ge $w[0] -and $r[1] -ge $w[1] -and $r[2] -le $w[2] -and $r[3] -le $w[3]) "rect=$($kv['rect']) work=$($kv['work']) scale=$($kv['scale'])"
# Independent of Wren's own reading: the monitor Windows Forms says the target is on. (This
# script is not DPI aware, so with mixed scaling its numbers are virtualised; trust only the
# 100% case.)
$tw = [Windows.Forms.Screen]::FromHandle($targetHwnd).WorkingArea
Check 'on-target-monitor' ($r[0] -ge $tw.Left -and $r[2] -le $tw.Right -and $r[1] -ge $tw.Top -and $r[3] -le $tw.Bottom) "target-work=$($tw.Left),$($tw.Top),$($tw.Right),$($tw.Bottom)"

$root = [Windows.Automation.AutomationElement]::RootElement
$cond = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::NativeWindowHandleProperty, [int]$hwnd)
$top = $root.FindFirst([Windows.Automation.TreeScope]::Children, $cond)
Check 'uia-top-level' ($null -ne $top -and $top.Current.Name -eq 'Wren recording indicator') $(if ($top) { "name='$($top.Current.Name)'" })
function Find-Name([string]$Like, [int]$Seconds = 4) {
  for ($i = 0; $i -lt $Seconds * 4; $i++) {
    $all = [Windows.Automation.AutomationElement]::FromHandle($hwnd).FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    foreach ($e in $all) { if ($e.Current.Name -like $Like) { return $e } }
    Start-Sleep -Milliseconds 250
  }
  return $null
}
$said = Find-Name 'Listening.'
Check 'uia-says-listening' ($null -ne $said) $(if ($said) { "type=$($said.Current.ControlType.ProgrammaticName)" })

# Click the title (not a button): focus must stay in the target.
$label = Find-Name 'Listening'
if ($label) {
  $b = $label.Current.BoundingRectangle
  Click-At ([int]($b.X + $b.Width / 2)) ([int]($b.Y + $b.Height / 2)); Start-Sleep -Milliseconds 500
}
Check 'click-keeps-focus' (-not (Is-Wren ([HudW]::GetForegroundWindow())))

# 2. Locked: clicking "Done" reaches Wren (the window is never activated, but takes clicks).
$locked = Wait-Line '^HUD update Locked' 6
Check 'locked-shown' ($null -ne $locked)
$done = Find-Name 'Done*'
if ($done) {
  $b = $done.Current.BoundingRectangle
  Click-At ([int]($b.X + $b.Width / 2)) ([int]($b.Y + $b.Height / 2))
}
$finish = Wait-Line '^HUD command Stop' 3
Check 'button-click-reaches-wren' ($null -ne $finish)
Check 'button-click-keeps-focus' (-not (Is-Wren ([HudW]::GetForegroundWindow())))
$said = Find-Name 'Transcribing.'
Check 'uia-says-transcribing' ($null -ne $said)

# 3. Review: takes focus into the text box, takes typing and Enter, then gives focus back.
$taken = Wait-Line '^HUD focus taken' 8
Write-Output $taken
$kv = Values $taken
Check 'review-takes-focus' ($kv['ok'] -eq 'true' -and [IntPtr][long]$kv['foreground'] -eq $hwnd)
Start-Sleep -Milliseconds 500
$focused = [Windows.Automation.AutomationElement]::FocusedElement
Check 'review-editor-focused' ($focused -and $focused.Current.Name -eq 'Dictated text' -and $focused.Current.ControlType -eq [Windows.Automation.ControlType]::Edit) $(if ($focused) { "focused='$($focused.Current.Name)' type=$($focused.Current.ControlType.ProgrammaticName)" })
# Type only if Wren's indicator really has focus, so keys never land in another app.
if ([HudW]::GetForegroundWindow() -eq $hwnd) {
  [System.Windows.Forms.SendKeys]::SendWait(' Checked by script.')
  Start-Sleep -Milliseconds 300
  if ([HudW]::GetForegroundWindow() -eq $hwnd) { [System.Windows.Forms.SendKeys]::SendWait('{ENTER}') }
}
$approve = Wait-Line '^HUD command ApproveReview' 4
# The command line shows only a length (dictated text is never logged); the demo, whose text
# is a sample, also prints the text itself.
$reviewText = Wait-Line '^HUD review-text' 2
Check 'review-enter-inserts-edited-text' ($approve -and $reviewText -like '*Checked by script.*') "$approve"
$returned = Wait-Line '^HUD focus returned' 4
Write-Output $returned
$kv = Values $returned
Check 'review-returns-focus' ($kv['ok'] -eq 'true' -and [IntPtr][long]$kv['to'] -eq $targetHwnd) "to=$($kv['to']) target=$([long]$targetHwnd)"
Start-Sleep -Milliseconds 300
Check 'target-foreground-after-review' ([HudW]::GetForegroundWindow() -eq $targetHwnd)

# 4. Inserted hides itself.
Check 'inserted-shown' ($null -ne (Wait-Line '^HUD update Inserted' 3))
$said = Find-Name 'Inserted into Wren preview*'
Check 'uia-says-inserted' ($null -ne $said)
Check 'inserted-hides-itself' ($null -ne (Wait-Line '^HUD hide' 5))

# 5. Nothing heard, can't paste, no microphone, engine failure.
Check 'nothing-heard-shown' ($null -ne (Wait-Line '^HUD show NothingHeard' 10))
Check 'uia-says-nothing-heard' ($null -ne (Find-Name 'Didn*t catch anything*'))
Start-Sleep -Milliseconds 6000
Check 'nothing-heard-hides-itself' (@(Select-String -Path $out -Pattern '^HUD hide').Count -ge 2)
Check 'cant-paste-shown' ($null -ne (Wait-Line '^HUD show CantPaste' 6))
Check 'uia-says-cant-paste' ($null -ne (Find-Name 'Couldn*t paste into Wren preview*'))
Check 'no-microphone-shown' ($null -ne (Wait-Line '^HUD update NoMicrophone' 6))
Check 'uia-says-no-microphone' ($null -ne (Find-Name 'Microphone unavailable*'))
Check 'engine-failure-shown' ($null -ne (Wait-Line '^HUD update RecognitionFailed' 6))

# 6. Ends hidden, without focus.
$end = Wait-Line '^HUD demo end' 10
$wren.WaitForExit(10000) | Out-Null
Check 'demo-finished' ($null -ne $end)
Check 'focus-with-target-at-end' (-not (Is-Wren ([HudW]::GetForegroundWindow())))
Remove-Item $out -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
Stop-Process $target -Force -ErrorAction SilentlyContinue
if (-not $wren.HasExited) { Stop-Process $wren -Force }
$failed = @($results | Where-Object { $_ -like 'FAIL*' }).Count
Write-Output ("{0} checks, {1} failed" -f $results.Count, $failed)
exit $failed
