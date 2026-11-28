using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Pipes;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Speech.Recognition;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace WrenWindows
{
    internal static class Program
    {
        private static Mutex _singleInstanceMutex;

        [STAThread]
        public static int Main(string[] args)
        {
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
            Application.ThreadException += (sender, e) => MessageBox.Show(WrenErrors.Describe(e.Exception), "Wren", MessageBoxButtons.OK, MessageBoxIcon.Error);
            try { return Run(args); }
            catch (Exception ex) { MessageBox.Show(WrenErrors.Describe(ex), "Wren could not complete the operation", MessageBoxButtons.OK, MessageBoxIcon.Error); return 1; }
        }

        private static int Run(string[] args)
        {
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);

            args = CliProgram.ConfigureArguments(args);

            if (args != null && args.Length > 0)
            {
                string first = args[0];
                if (first.StartsWith("wren://", StringComparison.OrdinalIgnoreCase))
                {
                    SendIpcCommand(first);
                    return 0;
                }
                if (string.Equals(first, "transcribe", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(first, "--help", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(first, "-h", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(first, "--version", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(first, "--run-self-tests", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(first, "--status", StringComparison.OrdinalIgnoreCase))
                {
                    return CliProgram.RunCli(args);
                }
            }

            bool createdNew;
            _singleInstanceMutex = new Mutex(true, WrenIpc.MutexName, out createdNew);
            if (!createdNew)
            {
                if (args != null && args.Length == 1 && File.Exists(args[0]))
                {
                    SendIpcCommand("file:" + Path.GetFullPath(args[0]));
                }
                else
                {
                    SendIpcCommand("wren://settings");
                }
                return 0;
            }

            using (var context = new WrenApplicationContext(args))
            {
                Application.Run(context);
            }

            return 0;
        }

        public static string SendIpcCommand(string command)
        {
            return WrenIpc.Send(command);
        }
    }

    public sealed class WrenApplicationContext : ApplicationContext
    {
        private AppSettings _settings;
        private List<TranscriptHistoryItem> _history;
        private readonly NotifyIcon _trayIcon;
        private readonly ContextMenuStrip _trayMenu;
        private readonly RecordingHudForm _hud;
        private readonly DictionaryToastForm _toast;
        private readonly TrayFlyoutForm _flyout;
        private readonly AudioCaptureAndSpeechEngine _audioEngine;
        private SettingsWindow _settingsWindow;
        private CancellationTokenSource _ipcCts;

        private IntPtr _kbHook = IntPtr.Zero;
        private Win32Native.LowLevelProc _kbProc;
        private bool _triggerKeyDown;
        private DateTime _triggerDownUtc;
        private DateTime _lastTriggerTapUtc;
        private bool _isRecording;
        private bool _isLatchedHandsFree;
        private TargetContextInfo _activeTarget;
        private Image _appLogo;
        private CancellationTokenSource _processingCts;
        private Task _processingTask;
        private PendingDictation _pending;
        private readonly System.Windows.Forms.Timer _recordingLimit = new System.Windows.Forms.Timer();
        private sealed class PendingDictation
        {
            public TargetContextInfo Target;
            public AppSettings Settings;
            public string Raw, Final, Wav;
            public double Duration;
            public List<string> Trace;
        }

        public WrenApplicationContext(string[] args)
        {
            _settings = WrenStorage.LoadSettings();
            _history = WrenStorage.LoadHistory();
            WrenStorage.ApplyAudioRetention(_settings.AudioAutoDeletePolicy, _history);
            _recordingLimit.Tick += (sender, e) => StopAndCommitRecording();
            _appLogo = LoadEmbeddedImage("AppIcon.png");
            Icon trayIco = LoadEmbeddedIcon() ?? SystemIcons.Application;

            _hud = new RecordingHudForm(_settings);
            var hudHandle = _hud.Handle; // Create on the UI thread before worker callbacks can arrive.
            _hud.OnFinishRequested += () => SafeInvoke(StopAndCommitRecording);
            _hud.OnCancelRequested += () => SafeInvoke(CancelRecording);
            _hud.OnReviewApproved += text => SafeInvoke(() => { if (_pending != null) CommitFinalText(_pending.Raw, text, _pending.Duration, _pending.Wav, _pending.Trace); });
            _hud.OnPeekPasteRequested += text => SafeInvoke(() =>
            {
                var target = ContextAndInsertionService.CaptureActiveTarget(_settings.DeveloperModeEnabled, _settings.ContextAwarenessEnabled);
                ContextAndInsertionService.InsertTextAtTarget(target, text, false, _settings.RestoreClipboardAfterPaste);
            });

            if (_settings.HudStyle == HudStyle.TopEdgeStage && (_settings.TopEdgePeekEnabled || _settings.VoiceActivationArmed))
            {
                _hud.Show();
            }

            _toast = new DictionaryToastForm();
            _toast.OnAcceptSuggestion += (heard, corrected) =>
            {
                _settings.DictionaryTerms.Add(new DictionaryTerm { Term = corrected, Language = _settings.SpokenLanguage, UsageCount = 1 });
                _settings.DictionaryReplacements.Add(new DictionaryReplacement { Heard = heard, Written = corrected, Enabled = true });
                WrenStorage.SaveSettings(_settings);
            };

            _flyout = new TrayFlyoutForm(_settings, _history);
            _flyout.OnStartDictationClicked += () => ToggleDictation();
            _flyout.OnOpenSettingsClicked += () => ShowSettingsWindow("general");
            _flyout.OnTranscribeFileClicked += () => ShowSettingsWindow("transcribe");
            _flyout.OnPasteHistoryItem += text =>
            {
                var target = ContextAndInsertionService.CaptureActiveTarget(_settings.DeveloperModeEnabled, _settings.ContextAwarenessEnabled);
                ContextAndInsertionService.InsertTextAtTarget(target, text, false, _settings.RestoreClipboardAfterPaste);
            };

            _audioEngine = new AudioCaptureAndSpeechEngine();
            _audioEngine.OnSpectrumUpdated += bars => _hud.UpdateLiveSpectrum(bars);
            _audioEngine.OnVadSilenceStopTriggered += () => SafeInvoke(StopAndCommitRecording);

            // System Tray Menu
            _trayMenu = new ContextMenuStrip { Font = WrenFonts.Sans(9f, FontStyle.Regular) };
            _trayMenu.Items.Add(new ToolStripMenuItem("Wren 1.7.5 — Local Voice AI") { Enabled = false });
            _trayMenu.Items.Add(new ToolStripSeparator());
            _trayMenu.Items.Add(new ToolStripMenuItem("Start / Stop Dictation (" + _settings.HoldToTalkKey + ")", null, (s, e) => ToggleDictation()));
            _trayMenu.Items.Add(new ToolStripMenuItem("Open Tray Flyout (Now & History)", null, (s, e) => _flyout.ShowNearTray()));
            _trayMenu.Items.Add(new ToolStripMenuItem("Transcribe Audio / Video File...", null, (s, e) => ShowSettingsWindow("transcribe")));
            _trayMenu.Items.Add(new ToolStripSeparator());
            _trayMenu.Items.Add(new ToolStripMenuItem("Settings...", null, (s, e) => ShowSettingsWindow("general")));
            _trayMenu.Items.Add(new ToolStripSeparator());
            _trayMenu.Items.Add(new ToolStripMenuItem("Quit Wren", null, (s, e) => ExitThread()));

            _trayIcon = new NotifyIcon
            {
                Icon = trayIco,
                Text = "Wren 1.7.5 — Hold " + _settings.HoldToTalkKey + " to Dictate",
                ContextMenuStrip = _trayMenu,
                Visible = true
            };
            _trayIcon.MouseClick += (s, e) =>
            {
                if (e.Button == MouseButtons.Left)
                {
                    _flyout.RefreshData(_settings, _history);
                    _flyout.ShowNearTray();
                }
            };

            InstallKeyboardHook();
            // Legacy unsupported settings stay on disk until the user selects supported settings.
            StartIpcServer();

            bool startMinimized = args != null && args.Any(a => string.Equals(a, "--minimized", StringComparison.OrdinalIgnoreCase));
            if (!startMinimized)
            {
                ShowSettingsWindow("general");
                if (!_settings.OnboardingCompleted)
                {
                    using (var wiz = new OnboardingWizardDialog(_settings))
                    {
                        wiz.ShowDialog(_settingsWindow);
                        WrenStorage.SaveSettings(_settings);
                    }
                }
            }

            if (args != null && args.Length == 1 && File.Exists(args[0]))
            {
                ShowSettingsWindow("transcribe");
                _settingsWindow?.LoadAudioFileForTranscription(Path.GetFullPath(args[0]));
            }
        }

        private void SafeInvoke(Action action)
        {
            if (_hud != null && !_hud.IsDisposed && _hud.IsHandleCreated) _hud.BeginInvoke(action);
        }

        private void ShowSettingsWindow(string pageId)
        {
            if (_settingsWindow == null || _settingsWindow.IsDisposed)
            {
                _settingsWindow = new SettingsWindow(_settings, _history, _appLogo);
                Icon appIcon = LoadEmbeddedIcon();
                if (appIcon != null) _settingsWindow.Icon = appIcon;
                _settingsWindow.OnSettingsChanged += () =>
                {
                    string lastText = _history.FirstOrDefault()?.FormattedText ?? "";
                    _hud.UpdateSettings(_settings, lastText);
                    _flyout.RefreshData(_settings, _history);
                    WrenStorage.ApplyAudioRetention(_settings.AudioAutoDeletePolicy, _history);
                    ConfigureWakeWord(_settings.WakeWordEnabled);
                };
                _settingsWindow.OnStartDictationRequested += () => ToggleDictation();
                _settingsWindow.OnPreviewToastRequested += (heard, written) => _toast.ShowSuggestion(heard, written);
            }
            _settingsWindow.NavigateToPage(pageId);
        }

        private void InstallKeyboardHook()
        {
            _kbProc = KeyboardHookCallback;
            using (Process curProcess = Process.GetCurrentProcess())
            using (ProcessModule curModule = curProcess.MainModule)
            {
                IntPtr hMod = Win32Native.GetModuleHandle(curModule.ModuleName);
                _kbHook = Win32Native.SetWindowsHookEx(Win32Native.WH_KEYBOARD_LL, _kbProc, hMod, 0);
            }
        }

        private IntPtr KeyboardHookCallback(int nCode, IntPtr wParam, IntPtr lParam)
        {
            if (nCode >= 0)
            {
                int msg = wParam.ToInt32();
                int vkCode = Marshal.ReadInt32(lParam);
                bool isDown = (msg == Win32Native.WM_KEYDOWN || msg == Win32Native.WM_SYSKEYDOWN);
                bool isUp = (msg == Win32Native.WM_KEYUP || msg == Win32Native.WM_SYSKEYUP);

                if (isDown && vkCode == Win32Native.VK_ESCAPE && (_isRecording || _processingTask != null || _pending != null))
                {
                    SafeInvoke(CancelRecording);
                }
                else if (IsConfiguredTriggerKey(vkCode))
                {
                    if (isDown && !_triggerKeyDown)
                    {
                        _triggerKeyDown = true;
                        _triggerDownUtc = DateTime.UtcNow;

                        if (_isRecording && _isLatchedHandsFree)
                        {
                            SafeInvoke(StopAndCommitRecording);
                        }
                        else if (!_isRecording)
                        {
                            bool isDoubleTap = _settings.HandsFreeLatchEnabled &&
                                               (DateTime.UtcNow - _lastTriggerTapUtc).TotalMilliseconds <= 380;
                            _isLatchedHandsFree = isDoubleTap;
                            SafeInvoke(StartRecordingSession);
                        }
                    }
                    else if (isUp && _triggerKeyDown)
                    {
                        _triggerKeyDown = false;
                        double heldMs = (DateTime.UtcNow - _triggerDownUtc).TotalMilliseconds;
                        if (heldMs < 280)
                        {
                            _lastTriggerTapUtc = DateTime.UtcNow;
                            if (_settings.HandsFreeLatchEnabled)
                            {
                                _isLatchedHandsFree = true;
                            }
                            else
                            {
                                SafeInvoke(StopAndCommitRecording);
                            }
                        }
                        else if (!_isLatchedHandsFree)
                        {
                            SafeInvoke(StopAndCommitRecording);
                        }
                    }
                }
            }
            return Win32Native.CallNextHookEx(_kbHook, nCode, wParam, lParam);
        }

        private bool IsConfiguredTriggerKey(int vk)
        {
            string key = _settings.HoldToTalkKey ?? "RightAlt";
            if (key == "RightAlt") return vk == Win32Native.VK_RMENU;
            if (key == "RightCtrl") return vk == Win32Native.VK_RCONTROL;
            if (key == "RightWin") return vk == Win32Native.VK_RWIN;
            if (key == "CapsLock") return vk == Win32Native.VK_CAPITAL;
            if (key == "F23 (Copilot)") return vk == Win32Native.VK_F23;
            return vk == Win32Native.VK_RMENU;
        }

        public void ToggleDictation()
        {
            if (_isRecording)
                StopAndCommitRecording();
            else
            {
                _isLatchedHandsFree = true;
                StartRecordingSession();
            }
        }

        public void StartRecordingSession()
        {
            if (_isRecording || _processingTask != null || _pending != null) return;
            _activeTarget = ContextAndInsertionService.CaptureActiveTarget(_settings.DeveloperModeEnabled, _settings.ContextAwarenessEnabled);
            ConfigureWakeWord(_settings.WakeWordEnabled);
            if (_settings.VoiceActivationArmed) throw new WrenException("FEATURE_UNSUPPORTED", "Automatic voice activation is unavailable. Select supported settings in Models & Language.");
            // Check capabilities before opening the microphone, so unavailable languages/models cannot appear to record successfully.
            using (var check = AudioCaptureAndSpeechEngine.CreateRecognizer(_settings)) { }
            _audioEngine.StartRecording(_settings.SelectedMicrophoneIndex, _isLatchedHandsFree, _settings.VadSilenceStopSeconds);
            _isRecording = true;
            _recordingLimit.Interval = Math.Min(600, _settings.HandsFreeIdleTimeoutSeconds) * 1000;
            _recordingLimit.Start();
            if (_settings.SoundCuesEnabled) System.Media.SystemSounds.Beep.Play();
            _hud.ShowRecording("Windows Speech - release to transcribe");
        }

        public async void StopAndCommitRecording()
        {
            if (!_isRecording) return;
            _isRecording = false; _isLatchedHandsFree = false; _recordingLimit.Stop();
            try
            {
                var captured = _audioEngine.StopRecording(_settings.SaveAudioRecordings);
                byte[] pcm = _audioEngine.TakePendingAudio();
                var session = new PendingDictation { Target = _activeTarget, Duration = captured.Item2, Wav = captured.Item3 };
                // Freeze settings for this operation; changes in Settings cannot change an in-flight transcript.
                var settings = new System.Web.Script.Serialization.JavaScriptSerializer().Deserialize<AppSettings>(new System.Web.Script.Serialization.JavaScriptSerializer().Serialize(_settings));
                session.Settings = settings;
                _processingCts = new CancellationTokenSource();
                var token = _processingCts.Token;
                _hud.UpdateLiveCaption("Transcribing captured audio...");
                var recognition = Task.Run(() => AudioCaptureAndSpeechEngine.RecognizePcm(pcm, settings, token));
                _processingTask = recognition;
                session.Raw = await recognition;
                token.ThrowIfCancellationRequested();
                if (string.IsNullOrWhiteSpace(session.Raw)) throw new WrenException("NO_SPEECH", "No speech recognized. Nothing was inserted.");
                var pipeline = FormattingEngine.Process(session.Raw, settings, session.Target.Category, session.Target.WorkspaceFiles, session.Target.SelectedText, session.Target.PrecedingText, settings.AppStyleRules.FirstOrDefault(r => string.Equals(r.AppProcessName, session.Target.ProcessName, StringComparison.OrdinalIgnoreCase)));
                session.Final = pipeline.FinalText; session.Trace = pipeline.TraceSteps;
                _pending = session;
                if (settings.ReviewBeforeInsert) _hud.ShowReviewBeforeInsert(session.Final);
                else CommitFinalText(session.Raw, session.Final, session.Duration, session.Wav, session.Trace);
            }
            catch (OperationCanceledException) { _hud.HideHud(); }
            catch (Exception ex) { if (_pending == null) _hud.HideHud(); MessageBox.Show(WrenErrors.Describe(ex), "Wren", MessageBoxButtons.OK, MessageBoxIcon.Warning); }
            finally { _processingTask = null; _processingCts?.Dispose(); _processingCts = null; }
        }

        private void CommitFinalText(string rawText, string finalText, double durationSec, string wavPath, List<string> traceSteps)
        {
            var target = _pending == null ? _activeTarget : _pending.Target;
            var sessionSettings = _pending == null ? _settings : _pending.Settings;
            try { ContextAndInsertionService.InsertTextAtTarget(
                target,
                finalText,
                sessionSettings.CopyOnlyMode,
                sessionSettings.RestoreClipboardAfterPaste); }
            catch { _hud.ShowReviewBeforeInsert(finalText); throw; }
            // Insertion succeeded. A storage failure must not leave a button that pastes it again.
            _pending = null; _hud.HideHud();

            if (_settings.ContextAwarenessEnabled && _settings.LearnFromCorrections && !sessionSettings.CopyOnlyMode)
            {
                ContextAndInsertionService.StartPostPasteCorrectionObserver(target, finalText, (heard, corrected, app) =>
                {
                    _toast.ShowSuggestion(heard, corrected);
                });
            }

            int words = finalText.Split(new[] { ' ', '\r', '\n', '\t' }, StringSplitOptions.RemoveEmptyEntries).Length;
            int wpm = (int)Math.Round((words / Math.Max(0.8, durationSec)) * 60.0);

            var item = new TranscriptHistoryItem
            {
                TimestampUtc = DateTime.UtcNow,
                RawText = rawText,
                FormattedText = finalText,
                DurationSeconds = Math.Round(durationSec, 1),
                WordCount = words,
                Wpm = wpm,
                ModelId = sessionSettings.ActiveVoiceModelId,
                PolishLevelName = sessionSettings.PolishLevel.ToString(),
                TargetAppName = target.ProcessName.Replace(".exe", ""),
                CategoryName = target.Category.ToString(),
                TraceSteps = traceSteps,
                AudioWavPath = wavPath
            };

            WrenStorage.ApplyAudioRetention(_settings.AudioAutoDeletePolicy, _history);
            if (_settings.SaveHistory)
            {
                _history.Insert(0, item);
                WrenStorage.SaveHistory(_history);
            }

            _hud.UpdateSettings(_settings, finalText);
            _flyout.RefreshData(_settings, _history);
        }

        public void CancelRecording()
        {
            _processingCts?.Cancel();
            _pending = null;
            _recordingLimit.Stop();
            _isLatchedHandsFree = false;
            try { _audioEngine.StopRecording(false); _audioEngine.TakePendingAudio(); }
            finally { _isRecording = false; _hud.HideHud(); }
        }

        private void ConfigureWakeWord(bool enabled)
        {
            if (enabled) throw new WrenException("FEATURE_UNSUPPORTED", "Wake word activation is unavailable in this build. Select supported settings in Models & Language.");
        }

        private void StartIpcServer()
        {
            _ipcCts = new CancellationTokenSource();
            var token = _ipcCts.Token;
            Task.Run(async () =>
            {
                while (!token.IsCancellationRequested)
                {
                    try
                    {
                        using (var server = WrenIpc.CreateServer())
                        using (token.Register(() => server.Dispose()))
                        {
                            await server.WaitForConnectionAsync(token).ConfigureAwait(false);
                            string cmd = await WrenIpc.ReadLineAsync(server, token).ConfigureAwait(false);
                            WrenIpc.WriteLine(server, HandleIpcCommand(cmd.Trim()));
                        }
                    }
                    catch (Exception) { if (!token.IsCancellationRequested) await Task.Delay(120, token).ConfigureAwait(false); }
                }
            }, token);
        }

        private string HandleIpcCommand(string cmd)
        {
            if (cmd.StartsWith("file:", StringComparison.OrdinalIgnoreCase))
            {
                string path = cmd.Substring(5);
                SafeInvoke(() =>
                {
                    ShowSettingsWindow("transcribe");
                    _settingsWindow?.LoadAudioFileForTranscription(path);
                });
                return "ACCEPTED_FILE";
            }

            string lower = cmd.ToLowerInvariant();
            if (lower == "wren://start" || lower == "start" || lower == "wren://listen")
            {
                SafeInvoke(StartRecordingSession);
                return "ACCEPTED_START";
            }
            if (lower == "wren://stop" || lower == "stop")
            {
                SafeInvoke(StopAndCommitRecording);
                return "ACCEPTED_STOP";
            }
            if (lower == "wren://toggle" || lower == "toggle")
            {
                SafeInvoke(ToggleDictation);
                return "ACCEPTED_TOGGLE";
            }
            if (lower == "wren://cancel" || lower == "cancel")
            {
                SafeInvoke(CancelRecording);
                return "ACCEPTED_CANCEL";
            }
            if (lower == "wren://settings" || lower == "settings")
            {
                SafeInvoke(() => ShowSettingsWindow("general"));
                return "ACCEPTED_SETTINGS";
            }
            if (lower == "status")
            {
                return _isRecording ? "RECORDING" : _pending != null ? "REVIEW" : _processingTask != null ? "PROCESSING" : "IDLE";
            }
            return "ERROR_UNKNOWN_COMMAND";
        }

        private static Icon LoadEmbeddedIcon()
        {
            try
            {
                var asm = Assembly.GetExecutingAssembly();
                foreach (var name in asm.GetManifestResourceNames())
                {
                    if (name.EndsWith("AppIcon.ico", StringComparison.OrdinalIgnoreCase))
                    {
                        using (var s = asm.GetManifestResourceStream(name))
                            if (s != null) return new Icon(s);
                    }
                }
            }
            catch { }
            return null;
        }

        private static Image LoadEmbeddedImage(string suffix)
        {
            try
            {
                var asm = Assembly.GetExecutingAssembly();
                foreach (var name in asm.GetManifestResourceNames())
                {
                    if (name.EndsWith(suffix, StringComparison.OrdinalIgnoreCase))
                    {
                        using (var s = asm.GetManifestResourceStream(name))
                            if (s != null) return Image.FromStream(s);
                    }
                }
            }
            catch { }
            return null;
        }

        protected override void ExitThreadCore()
        {
            _recordingLimit.Stop(); _recordingLimit.Dispose();
            _processingCts?.Cancel();
            try { _ipcCts?.Cancel(); } catch { }
            try { if (_kbHook != IntPtr.Zero) Win32Native.UnhookWindowsHookEx(_kbHook); } catch { }
            try { _audioEngine?.Dispose(); } catch { }
            try { _trayIcon.Visible = false; _trayIcon.Dispose(); } catch { }
            try { _hud?.Close(); } catch { }
            try { _settingsWindow?.Close(); } catch { }
            base.ExitThreadCore();
        }
    }
}
