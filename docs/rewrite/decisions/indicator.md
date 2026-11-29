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
