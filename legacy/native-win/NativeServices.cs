using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Speech.Recognition;
using System.Speech.AudioFormat;
using System.Threading.Tasks;
using System.Text;
using System.Threading;
using System.Windows.Automation;
using System.Windows.Forms;

namespace WrenWindows
{
    public class TargetContextInfo
    {
        public IntPtr Hwnd { get; set; }
        public uint ProcessId { get; set; }
        public string ProcessName { get; set; } = "Desktop";
        public string WindowTitle { get; set; } = "";
        public string ControlName { get; set; } = "";
        public bool IsPasswordField { get; set; } = true;
        public int[] FocusRuntimeId { get; set; }
        public bool IsSearchField { get; set; }
        public AppFormattingCategory Category { get; set; } = AppFormattingCategory.StandardProse;
        public string SelectedText { get; set; } = "";
        public string PrecedingText { get; set; } = "";
        public List<string> WorkspaceFiles { get; set; } = new List<string>();
        public AutomationElement FocusedElement { get; set; }
    }

    public static class Win32Native
    {
        public const int WH_KEYBOARD_LL = 13;
        public const int WH_MOUSE_LL = 14;
        public const int WM_KEYDOWN = 0x0100;
        public const int WM_KEYUP = 0x0101;
        public const int WM_SYSKEYDOWN = 0x0104;
        public const int WM_SYSKEYUP = 0x0105;
        public const int WM_MBUTTONDOWN = 0x0207;
        public const int WM_MBUTTONUP = 0x0208;
        public const int WM_XBUTTONDOWN = 0x020B;
        public const int WM_XBUTTONUP = 0x020C;

        public const int VK_RMENU = 0xA5;    // Right Alt
        public const int VK_RCONTROL = 0xA3; // Right Ctrl
        public const int VK_RWIN = 0x5C;     // Right Win
        public const int VK_CAPITAL = 0x14;  // Caps Lock
        public const int VK_F23 = 0x86;      // Copilot Key
        public const int VK_ESCAPE = 0x1B;
        public const int VK_MEDIA_PLAY_PAUSE = 0xB3;
        public const int VK_VOLUME_MUTE = 0xAD;

        public delegate IntPtr LowLevelProc(int nCode, IntPtr wParam, IntPtr lParam);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern IntPtr SetWindowsHookEx(int idHook, LowLevelProc lpfn, IntPtr hMod, uint dwThreadId);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool UnhookWindowsHookEx(IntPtr hhk);

        [DllImport("user32.dll")]
        public static extern IntPtr CallNextHookEx(IntPtr hhk, int nCode, IntPtr wParam, IntPtr lParam);

        [DllImport("kernel32.dll", CharSet = CharSet.Auto)]
        public static extern IntPtr GetModuleHandle(string lpModuleName);

        [DllImport("user32.dll")]
        public static extern IntPtr GetForegroundWindow();

        [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();

        [DllImport("user32.dll")]
        public static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int count);

        [DllImport("user32.dll")]
        public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        [DllImport("user32.dll")]
        public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);

        [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Auto)]
        public static extern uint RegisterClipboardFormat(string lpszFormat);

        [StructLayout(LayoutKind.Sequential)]
        public struct WAVEFORMATEX
        {
            public ushort wFormatTag;
            public ushort nChannels;
            public uint nSamplesPerSec;
            public uint nAvgBytesPerSec;
            public ushort nBlockAlign;
            public ushort wBitsPerSample;
            public ushort cbSize;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct WAVEHDR
        {
            public IntPtr lpData;
            public uint dwBufferLength;
            public uint dwBytesRecorded;
            public IntPtr dwUser;
            public uint dwFlags;
            public uint dwLoops;
            public IntPtr lpNext;
            public IntPtr reserved;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
        public struct WAVEINCAPS
        {
            public ushort wMid;
            public ushort wPid;
            public uint vDriverVersion;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string szPname;
            public uint dwFormats;
            public ushort wChannels;
            public ushort wReserved1;
        }

        public delegate void WaveInProc(IntPtr hwi, uint uMsg, IntPtr dwInstance, IntPtr dwParam1, IntPtr dwParam2);

        [DllImport("winmm.dll")]
        public static extern int waveInGetNumDevs();

        [DllImport("winmm.dll", CharSet = CharSet.Auto)]
        public static extern int waveInGetDevCaps(IntPtr uDeviceID, out WAVEINCAPS pwic, uint cbwic);

        [DllImport("winmm.dll")]
        public static extern int waveInOpen(out IntPtr phwi, int uDeviceID, ref WAVEFORMATEX pwfx, WaveInProc dwCallback, IntPtr dwInstance, int fdwOpen);

        [DllImport("winmm.dll")]
        public static extern int waveInPrepareHeader(IntPtr hwi, IntPtr pwh, int cbwh);

        [DllImport("winmm.dll")]
        public static extern int waveInUnprepareHeader(IntPtr hwi, IntPtr pwh, int cbwh);

        [DllImport("winmm.dll")]
        public static extern int waveInAddBuffer(IntPtr hwi, IntPtr pwh, int cbwh);

        [DllImport("winmm.dll")]
        public static extern int waveInStart(IntPtr hwi);

        [DllImport("winmm.dll")]
        public static extern int waveInStop(IntPtr hwi);

        [DllImport("winmm.dll")]
        public static extern int waveInReset(IntPtr hwi);

        [DllImport("winmm.dll")]
        public static extern int waveInClose(IntPtr hwi);

        [DllImport("winmm.dll", CharSet = CharSet.Unicode)]
        public static extern bool PlaySound(string pszSound, IntPtr hmod, uint fdwSound);
    }

    public static class ContextAndInsertionService
    {
        public static TargetContextInfo CaptureActiveTarget(bool developerModeEnabled, bool contextAwarenessEnabled = true)
        {
            var info = new TargetContextInfo();
            try
            {
                IntPtr hwnd = Win32Native.GetForegroundWindow();
                info.Hwnd = hwnd;
                var sb = new StringBuilder(512);
                if (contextAwarenessEnabled) Win32Native.GetWindowText(hwnd, sb, 512);
                info.WindowTitle = sb.ToString();

                uint pid;
                Win32Native.GetWindowThreadProcessId(hwnd, out pid);
                info.ProcessId = pid;
                try
                {
                    var proc = Process.GetProcessById((int)pid);
                    info.ProcessName = proc.ProcessName + ".exe";
                }
                catch { info.ProcessName = "Application.exe"; }

                try
                {
                    var focused = AutomationElement.FocusedElement;
                    if (focused != null)
                    {
                        info.FocusedElement = focused;
                        info.FocusRuntimeId = focused.GetRuntimeId();
                        info.ControlName = contextAwarenessEnabled ? focused.Current.Name ?? "" : "";
                        info.IsPasswordField = focused.Current.IsPassword;
                        string ctrlType = focused.Current.LocalizedControlType ?? "";
                        info.IsSearchField = info.ControlName.IndexOf("search", StringComparison.OrdinalIgnoreCase) >= 0 ||
                                             ctrlType.IndexOf("search", StringComparison.OrdinalIgnoreCase) >= 0;

                        if (contextAwarenessEnabled && !info.IsPasswordField)
                        {
                            object patObj;
                            if (focused.TryGetCurrentPattern(TextPattern.Pattern, out patObj))
                            {
                                var tp = (TextPattern)patObj;
                                var sel = tp.GetSelection();
                                if (sel != null && sel.Length > 0)
                                {
                                    info.SelectedText = sel[0].GetText(500) ?? "";
                                }
                            }
                            else if (focused.TryGetCurrentPattern(ValuePattern.Pattern, out patObj))
                            {
                                var vp = (ValuePattern)patObj;
                                string val = vp.Current.Value ?? "";
                                if (val.Length > 0)
                                {
                                    info.PrecedingText = val.Length > 120 ? val.Substring(val.Length - 120) : val;
                                }
                            }
                        }
                    }
                }
                catch { }

                info.Category = CategorizeTarget(info.ProcessName, info.WindowTitle, info.ControlName, info.IsSearchField);

                if (developerModeEnabled && contextAwarenessEnabled)
                {
                    info.WorkspaceFiles = DiscoverWorkspaceFiles();
                }
            }
            catch { }
            return info;
        }

        public static AppFormattingCategory CategorizeTarget(string processName, string windowTitle, string controlName, bool isSearchField)
        {
            if (isSearchField) return AppFormattingCategory.Search;
            string p = (processName ?? "").ToLowerInvariant();
            string t = (windowTitle ?? "").ToLowerInvariant();
            string c = (controlName ?? "").ToLowerInvariant();

            bool isIdeAiChat = c.Contains("copilot") || c.Contains("claude") || c.Contains("composer") ||
                               c.Contains("ai chat") || c.Contains("agent") || c.Contains("ask ");

            string[] devApps = {
                "windowsterminal.exe", "wt.exe", "powershell.exe", "pwsh.exe", "cmd.exe",
                "alacritty.exe", "wezterm-gui.exe", "kitty.exe", "warp.exe", "code.exe",
                "cursor.exe", "windsurf.exe", "zed.exe", "devenv.exe", "idea64.exe",
                "pycharm64.exe", "webstorm64.exe", "rider64.exe", "sublime_text.exe"
            };

            if (devApps.Contains(p))
            {
                return isIdeAiChat ? AppFormattingCategory.AiPrompt : AppFormattingCategory.ExactWords;
            }
            if (p.Contains("claude") || p.Contains("chatgpt") || t.Contains("claude") || t.Contains("chatgpt") || t.Contains("gemini") || t.Contains("perplexity"))
                return AppFormattingCategory.AiPrompt;
            if (p.Contains("slack") || p.Contains("discord") || p.Contains("whatsapp") || p.Contains("telegram") || p.Contains("signal") || p.Contains("teams"))
                return AppFormattingCategory.ChatMessage;
            if (p.Contains("outlook") || p.Contains("olk") || p.Contains("thunderbird") || t.Contains("gmail") || t.Contains("fastmail"))
                return AppFormattingCategory.Email;
            if (p.Contains("obsidian") || p.Contains("notion") || p.Contains("logseq") || p.Contains("typora") || p.Contains("craft"))
                return AppFormattingCategory.MarkdownNote;
            if (p.Contains("linear") || t.Contains("linear") || t.Contains("jira") || t.Contains("github"))
                return AppFormattingCategory.Issue;
            if (t.Contains("x.com") || t.Contains("twitter") || t.Contains("linkedin"))
                return AppFormattingCategory.PublicPost;

            return AppFormattingCategory.StandardProse;
        }

        private static List<string> DiscoverWorkspaceFiles()
        {
            var files = new List<string>();
            try
            {
                string cwd = Environment.CurrentDirectory;
                if (Directory.Exists(cwd))
                {
                    foreach (var f in Directory.GetFiles(cwd, "*.*", SearchOption.TopDirectoryOnly).Take(60))
                    {
                        files.Add(Path.GetFileName(f));
                    }
                }
            }
            catch { }
            return files;
        }

        private static void ValidateInsertionTarget(TargetContextInfo target)
        {
            if (target == null || target.Hwnd == IntPtr.Zero || target.IsPasswordField || target.FocusRuntimeId == null)
                throw new WrenException("TARGET_UNSAFE", "Cannot verify the destination field. Copy the transcript from review instead.");
            uint pid; Win32Native.GetWindowThreadProcessId(target.Hwnd, out pid);
            if (pid != target.ProcessId) throw new WrenException("TARGET_CHANGED", "The original application closed or changed.");
            if (Win32Native.GetForegroundWindow() != target.Hwnd)
            {
                Win32Native.SetForegroundWindow(target.Hwnd);
                Thread.Sleep(50);
            }
            var focused = AutomationElement.FocusedElement;
            if (Win32Native.GetForegroundWindow() != target.Hwnd || focused == null || focused.Current.ProcessId != target.ProcessId ||
                focused.Current.IsPassword || !target.FocusRuntimeId.SequenceEqual(focused.GetRuntimeId()))
                throw new WrenException("TARGET_CHANGED", "Focus changed. The transcript was not pasted; copy it from review.");
        }

        private static DataObject SnapshotClipboard()
        {
            var snapshot = new DataObject();
            var current = Clipboard.GetDataObject();
            if (current == null) return snapshot;
            foreach (string format in current.GetFormats(false))
            {
                object value = current.GetData(format, false);
                if (value == null) throw new WrenException("CLIPBOARD_UNAVAILABLE", "Cannot preserve clipboard format " + format + ". Paste was cancelled.");
                var stream = value as MemoryStream;
                if (stream != null) value = new MemoryStream(stream.ToArray());
                var image = value as System.Drawing.Image;
                if (image != null) value = image.Clone();
                snapshot.SetData(format, false, value);
            }
            return snapshot;
        }

        public static void InsertTextAtTarget(TargetContextInfo target, string text, bool copyOnly, bool restoreClipboard)
        {
            if (string.IsNullOrEmpty(text)) return;
            if (!copyOnly) ValidateInsertionTarget(target);
            DataObject previous = restoreClipboard && !copyOnly ? SnapshotClipboard() : null;
            var data = new DataObject();
            data.SetData(DataFormats.UnicodeText, true, text);
            data.SetData("ExcludeClipboardContentFromMonitorProcessing", false, new MemoryStream(new byte[] { 1, 0, 0, 0 }));
            data.SetData("CanIncludeInClipboardHistory", false, new MemoryStream(new byte[] { 0, 0, 0, 0 }));
            data.SetData("CanUploadToCloudClipboard", false, new MemoryStream(new byte[] { 0, 0, 0, 0 }));
            Clipboard.SetDataObject(data, true);
            uint sequence = Win32Native.GetClipboardSequenceNumber();
            try
            {
                if (copyOnly) return;
                ValidateInsertionTarget(target);
                const byte control = 0x11, shift = 0x10, v = 0x56;
                bool terminal = new[] { "windowsterminal.exe", "wt.exe", "alacritty.exe", "wezterm-gui.exe" }.Contains(target.ProcessName.ToLowerInvariant());
                try
                {
                    Win32Native.keybd_event(control, 0, 0, UIntPtr.Zero);
                    if (terminal) Win32Native.keybd_event(shift, 0, 0, UIntPtr.Zero);
                    Win32Native.keybd_event(v, 0, 0, UIntPtr.Zero);
                }
                finally
                {
                    Win32Native.keybd_event(v, 0, 2, UIntPtr.Zero);
                    if (terminal) Win32Native.keybd_event(shift, 0, 2, UIntPtr.Zero);
                    Win32Native.keybd_event(control, 0, 2, UIntPtr.Zero);
                }
            }
            finally
            {
                if (previous != null)
                {
                    var timer = new System.Windows.Forms.Timer { Interval = 400 };
                    timer.Tick += (sender, args) => {
                        timer.Stop(); timer.Dispose();
                        try {
                            if (Win32Native.GetClipboardSequenceNumber() == sequence)
                            {
                                if (previous.GetFormats(false).Length == 0) Clipboard.Clear();
                                else Clipboard.SetDataObject(previous, true);
                            }
                        }
                        catch (Exception ex) { MessageBox.Show("Could not restore the clipboard: " + ex.Message, "Wren"); }
                    };
                    timer.Start();
                }
            }
        }

        public static void StartPostPasteCorrectionObserver(
            TargetContextInfo target,
            string pastedText,
            Action<string, string, string> onSuggestionDetected)
        {
            if (target == null || target.IsPasswordField || target.FocusedElement == null || string.IsNullOrWhiteSpace(pastedText))
                return;

            int checksRemaining = 6;
            var timer = new System.Windows.Forms.Timer { Interval = 2500 };
            timer.Tick += (s, e) =>
            {
                checksRemaining--;
                if (checksRemaining <= 0)
                {
                    timer.Stop();
                    timer.Dispose();
                    return;
                }
                try
                {
                    object patObj;
                    if (target.FocusedElement.TryGetCurrentPattern(ValuePattern.Pattern, out patObj))
                    {
                        string currentVal = ((ValuePattern)patObj).Current.Value ?? "";
                        if (!string.IsNullOrWhiteSpace(currentVal) && currentVal != pastedText)
                        {
                            string heard, corrected;
                            if (TryDetectWordCorrection(pastedText, currentVal, out heard, out corrected))
                            {
                                timer.Stop();
                                timer.Dispose();
                                onSuggestionDetected(heard, corrected, target.ProcessName);
                            }
                        }
                    }
                }
                catch
                {
                    timer.Stop();
                    timer.Dispose();
                }
            };
            timer.Start();
        }

        public static bool TryDetectWordCorrection(string pastedText, string editedText, out string heard, out string corrected)
        {
            heard = "";
            corrected = "";
            char[] trimChars = { '.', ',', '!', '?', ';', ':', '"', '\'', '(', ')' };
            var pWords = pastedText.Split(new[] { ' ', '\r', '\n', '\t' }, StringSplitOptions.RemoveEmptyEntries)
                                   .Select(w => w.Trim(trimChars)).Where(w => w.Length > 0).ToArray();
            var eWords = editedText.Split(new[] { ' ', '\r', '\n', '\t' }, StringSplitOptions.RemoveEmptyEntries)
                                   .Select(w => w.Trim(trimChars)).Where(w => w.Length > 0).ToArray();

            if (pWords.Length == eWords.Length)
            {
                int diffIdx = -1;
                for (int i = 0; i < pWords.Length; i++)
                {
                    if (pWords[i] != eWords[i])
                    {
                        if (diffIdx != -1) return false;
                        diffIdx = i;
                    }
                }
                if (diffIdx != -1 && pWords[diffIdx].Length >= 3 && eWords[diffIdx].Length >= 3)
                {
                    if (FormattingEngine.Levenshtein(pWords[diffIdx].ToLowerInvariant(), eWords[diffIdx].ToLowerInvariant()) <= 4)
                    {
                        heard = pWords[diffIdx];
                        corrected = eWords[diffIdx];
                        return true;
                    }
                }
            }
            else if (pWords.Length == eWords.Length + 1 && eWords.Length >= 1)
            {
                for (int i = 0; i < eWords.Length; i++)
                {
                    if (string.Equals(pWords[i] + pWords[i + 1], eWords[i], StringComparison.OrdinalIgnoreCase))
                    {
                        heard = pWords[i] + " " + pWords[i + 1];
                        corrected = eWords[i];
                        return true;
                    }
                }
            }
            return false;
        }
    }

    public class AudioCaptureAndSpeechEngine : IDisposable
    {
        private IntPtr _waveIn = IntPtr.Zero;
        private Win32Native.WaveInProc _callback;
        private List<IntPtr> _headers = new List<IntPtr>();
        private List<IntPtr> _buffers = new List<IntPtr>();
        private MemoryStream _recordedPcm = new MemoryStream();
        private readonly object _captureGate = new object();
        private bool _stopping;
        private bool _stopRequested;
        private Exception _captureError;
        private DateTime _recordStartUtc;
        private bool _isRecording;

        public event Action<float[]> OnSpectrumUpdated;
        public event Action OnVadSilenceStopTriggered;

        private double _accumulatedSilenceSeconds;
        private bool _speechDetectedInSession;
        public double VadSilenceThresholdSeconds { get; set; } = 1.8;
        public bool AutoStopOnSilence { get; set; }

        public static List<string> GetMicrophones()
        {
            var list = new List<string> { "Default System Microphone" };
            try
            {
                int count = Win32Native.waveInGetNumDevs();
                for (int i = 0; i < count; i++)
                {
                    Win32Native.WAVEINCAPS caps;
                    if (Win32Native.waveInGetDevCaps((IntPtr)i, out caps, (uint)Marshal.SizeOf(typeof(Win32Native.WAVEINCAPS))) == 0)
                    {
                        list.Add(caps.szPname);
                    }
                }
            }
            catch { }
            return list;
        }

        public void StartRecording(int deviceIndex, bool autoStopOnSilence, double vadSilenceSeconds)
        {
            if (_isRecording) return;
            if (_waveIn != IntPtr.Zero) throw new WrenException("MICROPHONE_CLEANUP_PENDING", "Previous microphone cleanup failed. Cancel to retry before recording again.");
            _isRecording = true;
            _recordedPcm.Dispose();
            _recordedPcm = new MemoryStream();
            _stopping = false; _stopRequested = false; _captureError = null;
            _recordStartUtc = DateTime.UtcNow;
            _accumulatedSilenceSeconds = 0;
            _speechDetectedInSession = false;
            AutoStopOnSilence = autoStopOnSilence;
            VadSilenceThresholdSeconds = vadSilenceSeconds;

            try
            {
                var fmt = new Win32Native.WAVEFORMATEX
                {
                    wFormatTag = 1,
                    nChannels = 1,
                    nSamplesPerSec = 16000,
                    wBitsPerSample = 16,
                    nBlockAlign = 2,
                    nAvgBytesPerSec = 32000,
                    cbSize = 0
                };
                _callback = WaveInCallback;
                int devId = deviceIndex < 0 ? -1 : deviceIndex;
                CheckAudio(Win32Native.waveInOpen(out _waveIn, devId, ref fmt, _callback, IntPtr.Zero, 0x00030000), "open microphone");
                {
                    for (int i = 0; i < 4; i++)
                    {
                        int bufSize = 3200;
                        IntPtr buf = Marshal.AllocHGlobal(bufSize);
                        IntPtr hdrPtr = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(Win32Native.WAVEHDR)));
                        var hdr = new Win32Native.WAVEHDR
                        {
                            lpData = buf,
                            dwBufferLength = (uint)bufSize,
                            dwFlags = 0
                        };
                        Marshal.StructureToPtr(hdr, hdrPtr, false);
                        _buffers.Add(buf);
                        _headers.Add(hdrPtr);
                        CheckAudio(Win32Native.waveInPrepareHeader(_waveIn, hdrPtr, Marshal.SizeOf(typeof(Win32Native.WAVEHDR))), "prepare microphone buffer");
                        CheckAudio(Win32Native.waveInAddBuffer(_waveIn, hdrPtr, Marshal.SizeOf(typeof(Win32Native.WAVEHDR))), "queue microphone buffer");
                    }
                    CheckAudio(Win32Native.waveInStart(_waveIn), "start microphone");
                }
            }
            catch { StopRecording(false); throw; }
        }

        private void WaveInCallback(IntPtr hwi, uint uMsg, IntPtr dwInstance, IntPtr dwParam1, IntPtr dwParam2)
        {
            const uint MM_WIM_DATA = 0x3C0;
            if (uMsg != MM_WIM_DATA) return;
            lock (_captureGate)
            {
            if (!_isRecording) return;
            try
            {
                var hdr = (Win32Native.WAVEHDR)Marshal.PtrToStructure(dwParam1, typeof(Win32Native.WAVEHDR));
                if (hdr.dwBytesRecorded > 0)
                {
                    byte[] raw = new byte[hdr.dwBytesRecorded];
                    Marshal.Copy(hdr.lpData, raw, 0, raw.Length);
                    if (_recordedPcm.Length + raw.Length <= 32000L * 600) _recordedPcm.Write(raw, 0, raw.Length);
                    else RequestStop();

                    int sampleCount = raw.Length / 2;
                    float[] bars = new float[24];
                    double sumSq = 0;
                    int samplesPerBar = Math.Max(1, sampleCount / 24);
                    for (int b = 0; b < 24; b++)
                    {
                        double barSq = 0;
                        int start = b * samplesPerBar;
                        int end = Math.Min(sampleCount, start + samplesPerBar);
                        for (int s = start; s < end; s++)
                        {
                            short pcm = BitConverter.ToInt16(raw, s * 2);
                            double norm = pcm / 32768.0;
                            barSq += norm * norm;
                            sumSq += norm * norm;
                        }
                        double barRms = Math.Sqrt(barSq / Math.Max(1, end - start));
                        bars[b] = (float)Math.Min(1.0, barRms * 6.5);
                    }
                    OnSpectrumUpdated?.Invoke(bars);

                    double rms = Math.Sqrt(sumSq / Math.Max(1, sampleCount));
                    if (rms > 0.015)
                    {
                        _speechDetectedInSession = true;
                        _accumulatedSilenceSeconds = 0;
                    }
                    else
                    {
                        _accumulatedSilenceSeconds += 0.1;
                        if (AutoStopOnSilence && _speechDetectedInSession && _accumulatedSilenceSeconds >= VadSilenceThresholdSeconds)
                        {
                            RequestStop();
                        }
                    }
                }
                if (_isRecording && !_stopping && _waveIn != IntPtr.Zero)
                {
                    CheckAudio(Win32Native.waveInAddBuffer(_waveIn, dwParam1, Marshal.SizeOf(typeof(Win32Native.WAVEHDR))), "requeue microphone buffer");
                }
            }
            catch (Exception ex) { _captureError = ex; RequestStop(); }
            }
        }

        private void RequestStop()
        {
            if (_stopRequested) return;
            _stopRequested = true;
            ThreadPool.QueueUserWorkItem(_ => OnVadSilenceStopTriggered?.Invoke());
        }

        private static void CheckAudio(int result, string operation)
        {
            if (result != 0) throw new WrenException("MICROPHONE_FAILED", "Could not " + operation + " (Windows audio error " + result + "). Check device selection and microphone permissions.");
        }

        // Owns native cleanup. A failed reset/unprepare keeps the handles for a retry.
        public Tuple<string, double, string> StopRecording(bool saveWav)
        {
            lock (_captureGate) { _stopping = true; }
            if (_waveIn != IntPtr.Zero)
            {
                CheckAudio(Win32Native.waveInStop(_waveIn), "stop microphone");
                CheckAudio(Win32Native.waveInReset(_waveIn), "reset microphone");
                lock (_captureGate)
                {
                    _isRecording = false;
                    while (_headers.Count > 0)
                    {
                        int i = _headers.Count - 1;
                        CheckAudio(Win32Native.waveInUnprepareHeader(_waveIn, _headers[i], Marshal.SizeOf(typeof(Win32Native.WAVEHDR))), "release microphone buffer");
                        Marshal.FreeHGlobal(_headers[i]); Marshal.FreeHGlobal(_buffers[i]);
                        _headers.RemoveAt(i); _buffers.RemoveAt(i);
                    }
                    CheckAudio(Win32Native.waveInClose(_waveIn), "close microphone");
                    _waveIn = IntPtr.Zero;
                }
            }
            _isRecording = false;
            if (_captureError != null) { var error = _captureError; _captureError = null; throw new WrenException("MICROPHONE_FAILED", error.Message, error); }
            byte[] pcm;
            lock (_captureGate) { pcm = _recordedPcm.ToArray(); _recordedPcm.Dispose(); _recordedPcm = new MemoryStream(); }
            string wav = "";
            if (saveWav && pcm.Length > 0)
            {
                WrenStorage.EnsureDirectories();
                wav = Path.Combine(WrenStorage.AudioDir, "wren-" + Guid.NewGuid().ToString("N") + ".wav");
                WriteWavFile(wav, pcm, 16000);
            }
            // PCM is the single source for the recording and its transcript.
            _pendingPcm = pcm;
            return Tuple.Create("", pcm.Length / 32000.0, wav);
        }

        private byte[] _pendingPcm = new byte[0];
        public byte[] TakePendingAudio() { var bytes = _pendingPcm; _pendingPcm = new byte[0]; return bytes; }

        public static string RecognizePcm(byte[] pcm, AppSettings settings, CancellationToken token)
        {
            if (pcm.Length == 0) return "";
            using (var stream = new MemoryStream(pcm, false))
            using (var engine = CreateRecognizer(settings))
            {
                engine.SetInputToAudioStream(stream, new SpeechAudioFormatInfo(16000, AudioBitsPerSample.Sixteen, AudioChannel.Mono));
                return string.Join(" ", Recognize(engine, token).Select(r => r.Text));
            }
        }

        public static SpeechRecognitionEngine CreateRecognizer(AppSettings settings)
        {
            if (settings.ActiveVoiceModelId != "windows-speech-builtin")
                throw new WrenException("MODEL_UNSUPPORTED", "This build supports Windows Speech only. Select Windows Speech in Models & Language.");
            if (settings.AutoDetectLanguage || settings.TranslationEnabled)
                throw new WrenException("FEATURE_UNSUPPORTED", "Automatic language detection and translation are unavailable in this build.");
            var installed = SpeechRecognitionEngine.InstalledRecognizers();
            var match = installed.FirstOrDefault(r => string.Equals(r.Culture.Name, settings.SpokenLanguage, StringComparison.OrdinalIgnoreCase)) ??
                installed.FirstOrDefault(r => string.Equals(r.Culture.TwoLetterISOLanguageName, settings.SpokenLanguage, StringComparison.OrdinalIgnoreCase));
            if (match == null) throw new WrenException("LANGUAGE_UNAVAILABLE", "No installed Windows Speech recognizer for " + settings.SpokenLanguage + ". Install that speech language in Windows Settings or select an installed language.");
            var engine = new SpeechRecognitionEngine(match);
            try { engine.LoadGrammar(new DictationGrammar()); return engine; }
            catch { engine.Dispose(); throw; }
        }

        private static List<RecognitionResult> Recognize(SpeechRecognitionEngine engine, CancellationToken token)
        {
            // Completion has no disposable wait handle: a late SDK callback remains safe after cancellation.
            var results = new System.Collections.Concurrent.ConcurrentQueue<RecognitionResult>();
            var completed = new TaskCompletionSource<Exception>(TaskCreationOptions.RunContinuationsAsynchronously);
            EventHandler<SpeechRecognizedEventArgs> recognized = (sender, e) => { if (!string.IsNullOrWhiteSpace(e.Result.Text)) results.Enqueue(e.Result); };
            EventHandler<RecognizeCompletedEventArgs> finished = (sender, e) => completed.TrySetResult(e.Error);
            engine.SpeechRecognized += recognized; engine.RecognizeCompleted += finished;
            try
            {
                token.ThrowIfCancellationRequested();
                engine.RecognizeAsync(RecognizeMode.Multiple);
                using (var deadline = CancellationTokenSource.CreateLinkedTokenSource(token))
                {
                    var interrupted = Task.Delay(TimeSpan.FromMinutes(10), deadline.Token);
                    var outcome = Task.WhenAny(completed.Task, interrupted).GetAwaiter().GetResult();
                    if (outcome != completed.Task)
                    {
                        engine.RecognizeAsyncCancel();
                        if (Task.WhenAny(completed.Task, Task.Delay(5000)).GetAwaiter().GetResult() != completed.Task)
                            throw new WrenException("RECOGNITION_TIMEOUT", "Windows Speech did not finish cancelling.");
                        token.ThrowIfCancellationRequested();
                        throw new WrenException("RECOGNITION_TIMEOUT", "Recognition exceeded the ten minute processing limit.");
                    }
                    deadline.Cancel();
                    token.ThrowIfCancellationRequested();
                    var failure = completed.Task.GetAwaiter().GetResult();
                    if (failure != null) throw new WrenException("RECOGNITION_FAILED", failure.Message, failure);
                    return results.ToList();
                }
            }
            finally { engine.SpeechRecognized -= recognized; engine.RecognizeCompleted -= finished; }
        }

        public static void WriteWavFile(string filePath, byte[] pcm16Mono, int sampleRate)
        {
            using (var fs = new FileStream(filePath, FileMode.Create, FileAccess.Write))
            using (var bw = new BinaryWriter(fs))
            {
                bw.Write(Encoding.ASCII.GetBytes("RIFF"));
                bw.Write(36 + pcm16Mono.Length);
                bw.Write(Encoding.ASCII.GetBytes("WAVEfmt "));
                bw.Write(16);
                bw.Write((short)1);
                bw.Write((short)1);
                bw.Write(sampleRate);
                bw.Write(sampleRate * 2);
                bw.Write((short)2);
                bw.Write((short)16);
                bw.Write(Encoding.ASCII.GetBytes("data"));
                bw.Write(pcm16Mono.Length);
                bw.Write(pcm16Mono);
            }
        }

        public static void ValidateWav(string path)
        {
            try
            {
                using (var file = File.OpenRead(path))
                using (var reader = new BinaryReader(file))
                {
                    if (Encoding.ASCII.GetString(reader.ReadBytes(4)) != "RIFF") throw new FormatException("Expected RIFF header.");
                    long end = 8L + reader.ReadUInt32();
                    if (Encoding.ASCII.GetString(reader.ReadBytes(4)) != "WAVE" || end > file.Length || end < 12) throw new FormatException("Invalid WAV extent.");
                    bool format = false, data = false;
                    while (file.Position + 8 <= end)
                    {
                        string chunk = Encoding.ASCII.GetString(reader.ReadBytes(4));
                        uint size = reader.ReadUInt32(); long next = file.Position + size + (size & 1);
                        if (next > end) throw new FormatException("Truncated WAV chunk.");
                        if (chunk == "fmt ")
                        {
                            if (size < 16 || reader.ReadUInt16() != 1) throw new FormatException("Only uncompressed PCM WAV is supported.");
                            ushort channels = reader.ReadUInt16(); uint rate = reader.ReadUInt32();
                            uint bytesPerSecond = reader.ReadUInt32(); ushort block = reader.ReadUInt16(), bits = reader.ReadUInt16();
                            if (channels == 0 || rate == 0 || (bits != 8 && bits != 16) || block != channels * (bits / 8) || bytesPerSecond != (ulong)rate * block)
                                throw new FormatException("Invalid PCM format. Use 8-bit or 16-bit PCM WAV.");
                            format = true;
                        }
                        if (chunk == "data" && size > 0) data = true;
                        file.Position = next;
                    }
                    if (!format || !data || file.Position != end) throw new FormatException("Missing or invalid PCM format/audio chunks.");
                }
            }
            catch (Exception ex) when (ex is IOException || ex is FormatException)
            { throw new WrenException("AUDIO_INVALID", "Cannot read PCM WAV: " + ex.Message, ex); }
        }

        public static List<FileTranscriptPiece> TranscribeAudioFile(string audioFilePath, AppSettings settings, CancellationToken token = default(CancellationToken))
        {
            if (!File.Exists(audioFilePath)) throw new WrenException("FILE_NOT_FOUND", "Audio file not found: " + audioFilePath);
            if (!string.Equals(Path.GetExtension(audioFilePath), ".wav", StringComparison.OrdinalIgnoreCase))
                throw new WrenException("FORMAT_UNSUPPORTED", "Only WAV input is supported. Convert this file to PCM WAV first.");
            if (new FileInfo(audioFilePath).Length > 256L * 1024 * 1024)
                throw new WrenException("FILE_TOO_LARGE", "WAV input exceeds 256 MiB. Split the recording into smaller WAV files.");
            ValidateWav(audioFilePath);
            using (var engine = CreateRecognizer(settings))
            {
                try { engine.SetInputToWaveFile(audioFilePath); }
                catch (Exception ex) { throw new WrenException("AUDIO_INVALID", "Cannot read WAV audio: " + ex.Message, ex); }
                var results = Recognize(engine, token);
                if (results.Count == 0) throw new WrenException("NO_SPEECH", "No speech was recognized. No transcript was generated.");
                return results.Select((r, i) => new FileTranscriptPiece {
                    Index = i, StartSeconds = r.Audio.AudioPosition.TotalSeconds,
                    EndSeconds = (r.Audio.AudioPosition + r.Audio.Duration).TotalSeconds,
                    RawText = r.Text,
                    FormattedText = FormattingEngine.Process(r.Text, settings, AppFormattingCategory.StandardProse, null).FinalText
                }).ToList();
            }
        }

        public void Dispose()
        {
            StopRecording(false);
            _pendingPcm = new byte[0];
            _recordedPcm.Dispose();
        }
    }
}
