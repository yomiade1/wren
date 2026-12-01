# M8 check: the dictation key works while Wren's own window is in front.
#
# Found in M5: with Wren's window focused, Wren's keyboard hook got no keys (the window toolkit
# had registered the process for raw keyboard input, and Windows does not call a low-level hook
# in a process that is the foreground raw-input target). Fixed in M8 by turning raw device
# input off (`device_event_filter(Always)` in crates/wren-app/src/main.rs).
#
# The script starts Wren with a throwaway data folder whose dictation key is F13 (a key no
# keyboard has, so this copy of Wren never reacts to your own typing), puts Wren's window in
# front, holds F13 with an injected key press, and asks `wren-cli status` what Wren is doing. It then
# presses Esc (discarding the dictation, so nothing is pasted anywhere) and lets go. The same
# is repeated with a throwaway text window in front, as a control.
#
# Run from the repo root after `npm --prefix ui run build` and
# `cargo build -p wren-app -p wren-cli`:
#   powershell -ExecutionPolicy Bypass -File docs\rewrite\checklists\m8-own-window-key-check.ps1
# Keep hands off the keyboard and mouse for the ~30 s it runs. The microphone records for
# about a second each time; the recording is discarded.
param([string]$Exe = 'target\debug\wren.exe', [string]$Cli = 'target\debug\wren-cli.exe')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class KeyW {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out int p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
'@
$failed = 0
function Check([string]$Name, [bool]$Ok, [string]$Detail = '') {
  if (-not $Ok) { $script:failed++ }
  Write-Output (('{0} {1} {2}' -f ($(if ($Ok) { 'PASS' } else { 'FAIL' }), $Name, $Detail)).Trim())
}
# Brings a window to the front by clicking its title bar (a plain SetForegroundWindow from a
# background script is often refused).
function Focus-Window([IntPtr]$h) {
  [void][KeyW]::SetForegroundWindow($h)
  $r = New-Object KeyW+RECT; [void][KeyW]::GetWindowRect($h, [ref]$r)
  [void][KeyW]::SetCursorPos([int](($r.L + $r.R) / 2), $r.T + 14)
  [KeyW]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero); [KeyW]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 500
}
function Owner([IntPtr]$h) { $p = 0; [void][KeyW]::GetWindowThreadProcessId($h, [ref]$p); return $p }
$VK_F13 = 0x7C; $VK_ESCAPE = 0x1B; $KEYUP = 0x2
function Key([byte]$vk, [byte]$scan, [uint32]$flags) { [KeyW]::keybd_event($vk, $scan, $flags, [UIntPtr]::Zero) }

$data = Join-Path $env:TEMP ('wren-m8-key-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $data | Out-Null
# Setup finished, hold mode, no review: the plain path from key to listening.
# Written without a byte-order mark (Windows PowerShell's Set-Content would add one).
[IO.File]::WriteAllText((Join-Path $data 'settings.json'), '{ "settings": { "general": { "setup_completed": true }, "dictation": { "shortcut_key": "f13", "shortcut_mode": "hold" } } }', (New-Object Text.UTF8Encoding $false))
function Status { $o = & $Cli --data-dir $data status 2>&1 | Out-String; return @{ Code = $LASTEXITCODE; Text = $o.Trim() } }

$title = 'Wren M8 target ' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
$formScript = "Add-Type -AssemblyName System.Windows.Forms; `$f = New-Object Windows.Forms.Form; `$f.Text = '$title'; `$f.Width = 500; `$f.Height = 300; `$t = New-Object Windows.Forms.TextBox; `$t.Multiline = `$true; `$t.Dock = 'Fill'; `$f.Controls.Add(`$t); [void]`$f.ShowDialog()"
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($formScript))
$target = Start-Process powershell.exe -ArgumentList '-NoProfile', '-EncodedCommand', $encoded -PassThru
$wren = Start-Process -FilePath $Exe -ArgumentList '--data-dir', $data -PassThru
try {
  # Ready when the session exists: the log says so once the model is loaded and the hook is in.
  $ready = $false
  for ($i = 0; $i -lt 240 -and -not $ready; $i++) {
    Start-Sleep -Milliseconds 500
    $ready = [bool](Get-ChildItem (Join-Path $data 'logs') -ErrorAction SilentlyContinue |
      Select-String -Pattern 'dictation ready' -SimpleMatch | Select-Object -First 1)
  }
  if (-not $ready) { throw 'Wren did not become ready (see the log in ' + $data + '\logs)' }
  $wren.Refresh(); $main = $wren.MainWindowHandle
  for ($i = 0; $i -lt 40 -and $main -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $wren.Refresh(); $main = $wren.MainWindowHandle }
  $target.Refresh(); $targetHwnd = $target.MainWindowHandle
  if ($main -eq [IntPtr]::Zero -or $targetHwnd -eq [IntPtr]::Zero) { throw 'a window was not found' }
  $s = Status; Check 'idle-at-start' ($s.Code -eq 0 -and $s.Text -match 'state: idle') $s.Text

  foreach ($case in @(@{ Name = 'other-app-in-front'; Hwnd = $targetHwnd; Pid = $target.Id },
                      @{ Name = 'wren-in-front'; Hwnd = $main; Pid = $wren.Id })) {
    Focus-Window $case.Hwnd
    $front = (Owner ([KeyW]::GetForegroundWindow())) -eq $case.Pid
    Check "$($case.Name): window is in front" $front
    # Never press anything unless the window we meant is the one in front.
    if (-not $front) { continue }
    Key $VK_F13 0x64 0
    Start-Sleep -Milliseconds 1200
    $s = Status
    Check "$($case.Name): holding the key listens" ($s.Text -match 'state: listening') $s.Text
    if ((Owner ([KeyW]::GetForegroundWindow())) -eq $case.Pid) { Key $VK_ESCAPE 0x01 0; Key $VK_ESCAPE 0x01 $KEYUP }
    Start-Sleep -Milliseconds 300
    Key $VK_F13 0x64 $KEYUP
    Start-Sleep -Milliseconds 800
    $s = Status
    Check "$($case.Name): Esc discards" ($s.Text -match 'state: idle') $s.Text
  }
  # The watchdog must not think the hook was lost while Wren was in front.
  $reinstalled = [bool](Get-ChildItem (Join-Path $data 'logs') | Select-String -Pattern 'installed again' -SimpleMatch | Select-Object -First 1)
  Check 'hook-not-reinstalled' (-not $reinstalled)
} finally {
  # Never leave the key held down.
  Key $VK_F13 0x64 $KEYUP
  if (-not $wren.HasExited) { Stop-Process $wren -Force }
  if (-not $target.HasExited) { Stop-Process $target -Force }
  Start-Sleep -Milliseconds 500
  Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
}
if ($failed -gt 0) { Write-Output "$failed check(s) failed"; exit 1 }
Write-Output 'All checks passed'; exit 0
