# Decision: recording indicator window (M0 Spike B)

Date: 2026-11-28. Status: **decided, Tauri window.** M4 builds the real indicator on this.

## Question

Can the recording indicator be a Tauri 2 window, or does it need a native Win32 window? It must be:

1. top-most;
2. never take focus, neither when shown nor when clicked (finding R16, and section 2 of the plan: nothing steals focus from the app being typed into);
3. placed on the monitor of the focused window, at that monitor's scale (R17);
4. still exposed to screen readers, so Narrator can read and announce its state (U3, U6).

## Answer

A Tauri window built with `WebviewWindowBuilder` and these options meets 1 to 4:

```rust
.decorations(false).resizable(false).shadow(false)
.always_on_top(true)      // WS_EX_TOPMOST
.skip_taskbar(true)
.focused(false)
.focusable(false)         // tao sets WS_EX_NOACTIVATE; show() uses SW_SHOWNOACTIVATE
.visible(false)           // position first, then show()
```

The position comes from `MonitorFromWindow(GetForegroundWindow())` and that monitor's work area, in physical pixels, using the window's own scale factor. The app declares PerMonitorV2 in its manifest (M0), so Windows does not bitmap-stretch it.

A native window is not needed. The Tauri route keeps the indicator in the same HTML/CSS as the prototype, and WebView2 exposes the page to UI Automation without extra work.

## Evidence (run on Windows in this session)

Proof code: `crates/wren-app/examples/spike_indicator.rs`. Harness: `docs/rewrite/decisions/spike-indicator-check.ps1`. To reproduce:

```powershell
cargo build -p wren-app --example spike_indicator
powershell -ExecutionPolicy Bypass -File docs\rewrite\decisions\spike-indicator-check.ps1
```

The harness opens its own throwaway text window and gives it focus. It then starts the spike, which shows the indicator 3 s later and cycles its text through four states. The harness clicks the middle of the indicator and reads it through UI Automation.

Result on Windows 11 (build 26300), one 2560×1440 monitor at 100%, Tauri 2.13.0, WebView2 158.0.4370.45:

| Check | Result |
| --- | --- |
| Foreground window unchanged by `show()` | pass |
| `WS_EX_TOPMOST` set | pass |
| `WS_EX_NOACTIVATE` set | pass |
| Inside the work area of the focused window's monitor | pass |
| Clicking the indicator leaves the foreground window unchanged | pass |
| Top-level UIA element under the desktop root, named "Wren recording indicator" | pass |
| Status text readable through UIA (`ControlType.Text`, from `role="status"`) | pass |
| UIA text follows state changes | pass |
| Indicator never foreground during the 20 s run | pass |

## Not verified, carried to M4

- **Narrator announcements.** UIA exposure is proven, but no one has heard Narrator speak a state change. The managed UIA client used by the harness can't read `LiveSetting`. M4 must check by ear that `role="status"` / `aria-live` changes are announced with the indicator never focused. If they aren't, raise a UIA notification event from Rust (`UiaRaiseNotificationEvent`) on state change.
- **Second monitor and 200% scaling.** This machine has one monitor at 100%. The placement code uses physical pixels and the window's scale factor, but it has not run across two monitors with different scaling.
- **Review editor.** The review state (R16) must take focus on purpose and give it back afterwards. A `focusable(false)` window can't do that. M4 should either toggle focusability (`set_focusable(true)`, then `SetForegroundWindow`) or use a second, focusable window for review. Neither was tried here.
- **Transparency and rounded corners.** The spike used an opaque window. Transparent windows with WebView2 have known hit-testing and performance caveats; try it in M4 or keep the window opaque.
- **Elevated foreground apps.** Top-most z-order over an elevated window, and UIA from a non-elevated Narrator, were not tested.

## M4 outcome (2026-11-30)

The real indicator is built on this answer: `crates/wren-hud` (view, controller, placement,
Win32 focus and monitor helpers), `crates/wren-app/src/indicator.rs` (the window and its
thread) and `ui/src/indicator.*` (the page). What happened to the open points above:

- **Review editor:** one window. Review calls `set_focusable(true)` and then
  `SetForegroundWindow`, falling back to joining the foreground thread's input queue for the
  call (`wren_hud::windows::take_focus`). Tao's own `set_focus` was not used because it taps
  Alt, which can open the menu bar of the app being dictated into. Focus goes back with
  `SetForegroundWindow(previous)` before the review command is sent, then the window is made
  non-focusable again. Checked on Windows by `docs/rewrite/checklists/m4-indicator-check.ps1`
  (focus taken, the text box focused, typing and Enter work, focus returned to the target).
- **Narrator:** one visually hidden `role="status"` region carries one sentence per state;
  the live caption is `aria-hidden`. UI Automation reads each sentence (checked by the
  script). Hearing Narrator speak them is still a manual check
  (`checklists/m4-recording-indicator.md`, C); `UiaRaiseNotificationEvent` remains the
  fallback if it stays silent.
- **Second monitor:** placement uses the work area and effective DPI of the focused window's
  monitor, moves the window there before sizing it, and was checked on a second monitor at
  100%. Different scaling per monitor is a manual check (E).
- **Transparency:** kept opaque. Windows 11 rounds the corners of a floating indicator
  through `DWMWA_WINDOW_CORNER_PREFERENCE`; the top-edge position stays square.
- **Elevated foreground apps:** not tested.
