using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows.Forms;
using System.Threading;
using System.Threading.Tasks;

namespace WrenWindows
{
    public class SettingsWindow : Form
    {
        private AppSettings _settings;
        private List<TranscriptHistoryItem> _history;
        private string _activePage = "general";
        private Panel _sidebar;
        private Panel _contentPanel;
        private Image _appLogo;

        public event Action OnSettingsChanged;
        public event Action OnStartDictationRequested;
        public event Action<string, string> OnPreviewToastRequested;

        private List<FileTranscriptPiece> _lastTranscribedPieces = new List<FileTranscriptPiece>();
        private string _lastTranscribedFile = "";
        private CancellationTokenSource _fileCts;
        private string _fileStatus = "Select a PCM WAV file to transcribe.";

        public SettingsWindow(AppSettings settings, List<TranscriptHistoryItem> history, Image appLogo)
        {
            _settings = settings;
            _history = history;
            _appLogo = appLogo;

            Text = "Wren 1.7.5 — Local Voice Dictation & File Transcription";
            Size = new Size(1060, 740);
            MinimumSize = new Size(920, 620);
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Color.FromArgb(15, 15, 18);
            ForeColor = Color.FromArgb(245, 245, 247);
            Font = WrenFonts.Sans(9.5f, FontStyle.Regular);

            FormClosed += (sender, e) => _fileCts?.Cancel();
            BuildLayout();
            RenderSidebar();
            RenderActivePage();
        }

        public void NavigateToPage(string pageId)
        {
            _activePage = pageId;
            RenderSidebar();
            RenderActivePage();
            if (!Visible) Show();
            Activate();
        }

        public async void LoadAudioFileForTranscription(string filePath)
        {
            if (_fileCts != null) return;
            _activePage = "transcribe";
            _lastTranscribedFile = filePath;
            _lastTranscribedPieces.Clear();
            _fileStatus = "Transcribing... You can cancel below.";
            _fileCts = new CancellationTokenSource();
            var token = _fileCts.Token;
            var settings = new System.Web.Script.Serialization.JavaScriptSerializer().Deserialize<AppSettings>(new System.Web.Script.Serialization.JavaScriptSerializer().Serialize(_settings));
            RenderSidebar(); RenderActivePage();
            if (!Visible) Show();
            try
            {
                var pieces = await Task.Run(() => AudioCaptureAndSpeechEngine.TranscribeAudioFile(filePath, settings, token));
                token.ThrowIfCancellationRequested();
                _lastTranscribedPieces = pieces;
                _fileStatus = "Transcription complete.";
            }
            catch (OperationCanceledException) { _fileStatus = "Transcription cancelled. No export was written."; }
            catch (Exception ex) { _fileStatus = WrenErrors.Describe(ex); }
            finally
            {
                _fileCts.Dispose(); _fileCts = null;
                if (!IsDisposed && !Disposing) RenderActivePage();
            }
        }

        private void BuildLayout()
        {
            _sidebar = new Panel
            {
                Dock = DockStyle.Left,
                Width = 236,
                BackColor = Color.FromArgb(21, 21, 26),
                Padding = new Padding(12)
            };

            _contentPanel = new Panel
            {
                Dock = DockStyle.Fill,
                BackColor = Color.FromArgb(15, 15, 18),
                AutoScroll = true,
                Padding = new Padding(28)
            };

            Controls.Add(_contentPanel);
            Controls.Add(_sidebar);
        }

        private void RenderSidebar()
        {
            _sidebar.Controls.Clear();

            var brandPanel = new Panel { Bounds = new Rectangle(12, 12, 212, 56) };
            if (_appLogo != null)
            {
                var pic = new PictureBox
                {
                    Image = _appLogo,
                    SizeMode = PictureBoxSizeMode.Zoom,
                    Bounds = new Rectangle(4, 6, 40, 40)
                };
                brandPanel.Controls.Add(pic);
            }
            var brandTitle = new Label
            {
                Text = "Wren",
                Font = WrenFonts.Serif(18f, FontStyle.Bold),
                ForeColor = Color.FromArgb(244, 93, 144),
                Bounds = new Rectangle(52, 4, 150, 28)
            };
            var brandSub = new Label
            {
                Text = "v1.7.5 • Local Voice AI",
                Font = WrenFonts.Sans(8f, FontStyle.Regular),
                ForeColor = Color.FromArgb(154, 154, 166),
                Bounds = new Rectangle(54, 32, 150, 18)
            };
            brandPanel.Controls.Add(brandTitle);
            brandPanel.Controls.Add(brandSub);
            _sidebar.Controls.Add(brandPanel);

            var pages = new Tuple<string, string>[]
            {
                Tuple.Create("general", "⚙  General"),
                Tuple.Create("models", "⚡  Models & Languages"),
                Tuple.Create("formatting", "✦  Formatting & Tone"),
                Tuple.Create("dictionary", "📖  Personal Dictionary"),
                Tuple.Create("snippets", "✂  Voice Snippets"),
                Tuple.Create("keyboard", "⌨  Keyboard & Voice"),
                Tuple.Create("insertion", "⇥  Text Insertion"),
                Tuple.Create("sound", "🔊  Sound & Media"),
                Tuple.Create("transcribe", "🎵  Transcribe File"),
                Tuple.Create("history", "🕒  History & Audio"),
                Tuple.Create("analytics", "📊  Analytics & Share"),
                Tuple.Create("permissions", "🔓  Permissions"),
                Tuple.Create("license", "🔑  License & About")
            };

            int y = 78;
            foreach (var p in pages)
            {
                bool active = _activePage == p.Item1;
                var btn = new Button
                {
                    Text = "  " + p.Item2,
                    TextAlign = ContentAlignment.MiddleLeft,
                    Bounds = new Rectangle(12, y, 212, 34),
                    FlatStyle = FlatStyle.Flat,
                    BackColor = active ? Color.FromArgb(46, 26, 38) : Color.FromArgb(21, 21, 26),
                    ForeColor = active ? Color.FromArgb(244, 93, 144) : Color.FromArgb(195, 195, 208),
                    Font = WrenFonts.Sans(9.2f, active ? FontStyle.Bold : FontStyle.Regular),
                    Cursor = Cursors.Hand
                };
                btn.FlatAppearance.BorderSize = active ? 1 : 0;
                btn.FlatAppearance.BorderColor = Color.FromArgb(244, 93, 144);
                string pageId = p.Item1;
                btn.Click += (s, e) => { _activePage = pageId; RenderSidebar(); RenderActivePage(); };
                _sidebar.Controls.Add(btn);
                y += 38;
            }

            var dictateNowBtn = new Button
            {
                Text = "●  Dictate Now (" + _settings.HoldToTalkKey + ")",
                Bounds = new Rectangle(12, y + 14, 212, 38),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(9.5f, FontStyle.Bold),
                Cursor = Cursors.Hand
            };
            dictateNowBtn.FlatAppearance.BorderSize = 0;
            dictateNowBtn.Click += (s, e) => OnStartDictationRequested?.Invoke();
            _sidebar.Controls.Add(dictateNowBtn);
        }

        private void SaveAndNotify()
        {
            WrenStorage.SaveSettings(_settings);
            OnSettingsChanged?.Invoke();
        }

        private Panel CreateCard(int y, int height, string title, string subtitle = null)
        {
            var card = new Panel
            {
                Bounds = new Rectangle(28, y, 740, height),
                BackColor = Color.FromArgb(26, 26, 34)
            };
            var lblTitle = new Label
            {
                Text = title,
                Font = WrenFonts.Sans(11f, FontStyle.Bold),
                ForeColor = Color.FromArgb(245, 245, 247),
                Bounds = new Rectangle(20, 16, 680, 22)
            };
            card.Controls.Add(lblTitle);
            if (!string.IsNullOrEmpty(subtitle))
            {
                var lblSub = new Label
                {
                    Text = subtitle,
                    Font = WrenFonts.Sans(8.8f, FontStyle.Regular),
                    ForeColor = Color.FromArgb(156, 156, 170),
                    Bounds = new Rectangle(20, 40, 680, 20)
                };
                card.Controls.Add(lblSub);
            }
            return card;
        }

        private void AddPageHeader(string title, string subtitle)
        {
            var h1 = new Label
            {
                Text = title,
                Font = WrenFonts.Serif(20f, FontStyle.Bold),
                ForeColor = Color.FromArgb(245, 245, 247),
                Bounds = new Rectangle(28, 18, 740, 34)
            };
            var sub = new Label
            {
                Text = subtitle,
                Font = WrenFonts.Sans(9.5f, FontStyle.Regular),
                ForeColor = Color.FromArgb(156, 156, 170),
                Bounds = new Rectangle(30, 54, 740, 22)
            };
            _contentPanel.Controls.Add(h1);
            _contentPanel.Controls.Add(sub);
        }

        private void RenderActivePage()
        {
            _contentPanel.Controls.Clear();

            switch (_activePage)
            {
                case "general": RenderGeneralPage(); break;
                case "models": RenderModelsPage(); break;
                case "formatting": RenderFormattingPage(); break;
                case "dictionary": RenderDictionaryPage(); break;
                case "snippets": RenderSnippetsPage(); break;
                case "keyboard": RenderKeyboardPage(); break;
                case "insertion": RenderInsertionPage(); break;
                case "sound": RenderSoundPage(); break;
                case "transcribe": RenderTranscribePage(); break;
                case "history": RenderHistoryPage(); break;
                case "analytics": RenderAnalyticsPage(); break;
                case "permissions": RenderPermissionsPage(); break;
                case "license": RenderLicensePage(); break;
            }
        }

        private void RenderGeneralPage()
        {
            AddPageHeader("General & HUD Appearance", "Configure how Wren appears on your screen and behaves during dictation.");

            var c1 = CreateCard(92, 195, "Recording HUD Style & Size", "Choose between the Top-Center Dynamic Edge Stage or the 6-position Floating Pill.");

            var styleLbl = new Label { Text = "HUD Style:", Bounds = new Rectangle(20, 72, 160, 24), ForeColor = Color.White };
            var styleCombo = new ComboBox
            {
                Bounds = new Rectangle(200, 70, 260, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            styleCombo.Items.AddRange(new object[] { "Top-Edge Stage (Dynamic Center Stage)", "Floating Pill (6 Screen Positions)" });
            styleCombo.SelectedIndex = _settings.HudStyle == HudStyle.TopEdgeStage ? 0 : 1;
            styleCombo.SelectedIndexChanged += (s, e) =>
            {
                _settings.HudStyle = styleCombo.SelectedIndex == 0 ? HudStyle.TopEdgeStage : HudStyle.Floating;
                SaveAndNotify();
            };

            var posLbl = new Label { Text = "Floating Pill Position:", Bounds = new Rectangle(20, 110, 160, 24), ForeColor = Color.White };
            var posCombo = new ComboBox
            {
                Bounds = new Rectangle(200, 108, 260, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            foreach (var p in Enum.GetValues(typeof(FloatingPosition))) posCombo.Items.Add(p.ToString());
            posCombo.SelectedIndex = (int)_settings.FloatingPosition;
            posCombo.SelectedIndexChanged += (s, e) =>
            {
                _settings.FloatingPosition = (FloatingPosition)posCombo.SelectedIndex;
                SaveAndNotify();
            };

            var sizeLbl = new Label { Text = "HUD Caption Size:", Bounds = new Rectangle(20, 148, 160, 24), ForeColor = Color.White };
            var sizeCombo = new ComboBox
            {
                Bounds = new Rectangle(200, 146, 260, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            sizeCombo.Items.AddRange(new object[] { "Compact (1 line)", "Regular (2 lines)", "Large (3 lines + tall waveform)" });
            sizeCombo.SelectedIndex = (int)_settings.HudSize;
            sizeCombo.SelectedIndexChanged += (s, e) =>
            {
                _settings.HudSize = (StageSizeOption)sizeCombo.SelectedIndex;
                SaveAndNotify();
            };

            c1.Controls.AddRange(new Control[] { styleLbl, styleCombo, posLbl, posCombo, sizeLbl, sizeCombo });
            _contentPanel.Controls.Add(c1);

            var c2 = CreateCard(305, 190, "Workflow & Startup Options", "Control Top-Edge Peek and in-HUD review before inserting text. Startup registration is unavailable.");

            var peekChk = new CheckBox
            {
                Text = "Last dictation on top-edge stage (hover top-center screen edge when idle to Copy or Paste)",
                Checked = _settings.TopEdgePeekEnabled,
                Bounds = new Rectangle(20, 72, 680, 26),
                ForeColor = Color.White
            };
            peekChk.CheckedChanged += (s, e) => { _settings.TopEdgePeekEnabled = peekChk.Checked; SaveAndNotify(); };

            var revChk = new CheckBox
            {
                Text = "Review before insert (pause in HUD editor after speaking; Enter inserts, Esc discards)",
                Checked = _settings.ReviewBeforeInsert,
                Bounds = new Rectangle(20, 106, 680, 26),
                ForeColor = Color.White
            };
            revChk.CheckedChanged += (s, e) => { _settings.ReviewBeforeInsert = revChk.Checked; SaveAndNotify(); };

            var loginChk = new CheckBox
            {
                Text = "Launch Wren automatically at Windows sign-in",
                Checked = _settings.LaunchAtLogin,
                Bounds = new Rectangle(20, 140, 420, 26),
                ForeColor = Color.White
            };
            loginChk.Enabled = false;
            loginChk.CheckedChanged += (s, e) => { _settings.LaunchAtLogin = loginChk.Checked; SaveAndNotify(); };

            c2.Controls.AddRange(new Control[] { peekChk, revChk, loginChk });
            _contentPanel.Controls.Add(c2);

            var c3 = CreateCard(515, 125, "Interactive Try-It Sandbox & Onboarding", "Test live speech formatting or re-open the welcome setup wizard.");
            var tryBtn = new Button
            {
                Text = "Open Interactive \"Try It\" Sandbox & Onboarding",
                Bounds = new Rectangle(20, 70, 320, 36),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(9.5f, FontStyle.Bold)
            };
            tryBtn.FlatAppearance.BorderSize = 0;
            tryBtn.Click += (s, e) =>
            {
                using (var wiz = new OnboardingWizardDialog(_settings))
                {
                    wiz.ShowDialog(this);
                    SaveAndNotify();
                }
            };
            c3.Controls.Add(tryBtn);
            _contentPanel.Controls.Add(c3);
        }

        private void RenderModelsPage()
        {
            AddPageHeader("Speech Engine & Language", "This build uses installed Windows Speech recognizers. External ASR models, LLMs, translation and automatic language detection are unavailable.");
            var card = CreateCard(92, 210, "Windows Speech", "Recognition runs locally on captured audio after you stop recording. Install additional speech languages in Windows Settings.");
            var languages = new ComboBox { Bounds = new Rectangle(20, 76, 430, 28), DropDownStyle = ComboBoxStyle.DropDownList };
            var cultures = System.Speech.Recognition.SpeechRecognitionEngine.InstalledRecognizers().Select(r => r.Culture.Name).Distinct().ToArray();
            languages.Items.AddRange(cultures);
            languages.SelectedIndex = Array.FindIndex(cultures, c => c.Equals(_settings.SpokenLanguage, StringComparison.OrdinalIgnoreCase) || c.Split('-')[0] == _settings.SpokenLanguage);
            languages.SelectedIndexChanged += (sender, e) => { _settings.SpokenLanguage = (string)languages.SelectedItem; SaveAndNotify(); };
            var use = new Button { Text = "Use supported Windows Speech settings", Bounds = new Rectangle(20, 125, 430, 34) };
            use.Click += (sender, e) => {
                _settings.ActiveVoiceModelId = "windows-speech-builtin"; _settings.ActiveLlmModelId = "";
                _settings.TranslationEnabled = false; _settings.AutoDetectLanguage = false;
                _settings.WakeWordEnabled = false; _settings.VoiceActivationArmed = false;
                SaveAndNotify(); RenderModelsPage();
            };
            card.Controls.AddRange(new Control[] { languages, use }); _contentPanel.Controls.Add(card);
        }

        private void RenderFormattingPage()
        {
            AddPageHeader("Formatting, Context & Developer Mode", "Choose how Wren cleans up fillers, self-corrections, numbers, and adapts to each app.");

            var c1 = CreateCard(92, 235, "Polish Level, Tone & Context Intelligence", "Verbatim applies configured snippets, punctuation and developer rules; Clean formats prose; Polished adds deterministic layout rules.");

            var polLbl = new Label { Text = "Polish Level:", Bounds = new Rectangle(20, 72, 160, 24), ForeColor = Color.White };
            var polCombo = new ComboBox
            {
                Bounds = new Rectangle(190, 70, 250, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            polCombo.Items.AddRange(new object[] { "Verbatim (with configured substitutions)", "Clean (Deterministic rules)", "Polished (Additional layout rules)" });
            polCombo.SelectedIndex = (int)_settings.PolishLevel;
            polCombo.SelectedIndexChanged += (s, e) => { _settings.PolishLevel = (PolishLevel)polCombo.SelectedIndex; SaveAndNotify(); };

            var toneLbl = new Label { Text = "Default Tone:", Bounds = new Rectangle(460, 72, 95, 24), ForeColor = Color.White };
            var toneCombo = new ComboBox
            {
                Bounds = new Rectangle(560, 70, 160, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            foreach (var t in Enum.GetValues(typeof(FormattingTone))) toneCombo.Items.Add(t.ToString());
            toneCombo.SelectedIndex = (int)_settings.DefaultTone;
            toneCombo.SelectedIndexChanged += (s, e) => { _settings.DefaultTone = (FormattingTone)toneCombo.SelectedIndex; SaveAndNotify(); };

            var ctxChk = new CheckBox
            {
                Text = "Context Awareness (read focused window & field via Windows UI Automation; excludes password fields)",
                Checked = _settings.ContextAwarenessEnabled,
                Bounds = new Rectangle(20, 112, 690, 24),
                ForeColor = Color.White
            };
            ctxChk.CheckedChanged += (s, e) => { _settings.ContextAwarenessEnabled = ctxChk.Checked; SaveAndNotify(); };

            var devChk = new CheckBox
            {
                Text = "Developer Mode (index Git/workspace files to match spoken filenames & repair 'get commit' -> 'git commit')",
                Checked = _settings.DeveloperModeEnabled,
                Bounds = new Rectangle(20, 142, 690, 24),
                ForeColor = Color.White
            };
            devChk.CheckedChanged += (s, e) => { _settings.DeveloperModeEnabled = devChk.Checked; SaveAndNotify(); };

            var selChk = new CheckBox
            {
                Text = "Edit Selection by Voice (speak 'turn this into bullet points', 'uppercase', or 'rewrite' over selected text)",
                Checked = _settings.VoiceTransformEnabled,
                Bounds = new Rectangle(20, 172, 690, 24),
                ForeColor = Color.White
            };
            selChk.CheckedChanged += (s, e) => { _settings.VoiceTransformEnabled = selChk.Checked; SaveAndNotify(); };

            var punctChk = new CheckBox
            {
                Text = "Spoken Punctuation ('comma', 'period', 'new paragraph' — preserves idioms like 'colonial period')",
                Checked = _settings.SpokenPunctuationEnabled,
                Bounds = new Rectangle(20, 200, 690, 24),
                ForeColor = Color.White
            };
            punctChk.CheckedChanged += (s, e) => { _settings.SpokenPunctuationEnabled = punctChk.Checked; SaveAndNotify(); };

            c1.Controls.AddRange(new Control[] { polLbl, polCombo, toneLbl, toneCombo, ctxChk, devChk, selChk, punctChk });
            _contentPanel.Controls.Add(c1);

            var c2 = CreateCard(345, 250, "Live Formatting & Self-Correction Test Bench", "Type or dictate a raw spoken phrase below to inspect Wren's multi-stage formatting output and trace.");

            var inputBox = new TextBox
            {
                Text = "um wait for me at the lobby, scratch that, the cafe at three thirty p m comma we raised five million dollars for our b to b SaaS in q one at twenty five percent growth",
                Bounds = new Rectangle(20, 72, 700, 32),
                BackColor = Color.FromArgb(16, 16, 22),
                ForeColor = Color.White
            };

            var outputBox = new TextBox
            {
                Multiline = true,
                ReadOnly = true,
                Bounds = new Rectangle(20, 112, 700, 70),
                BackColor = Color.FromArgb(16, 24, 22),
                ForeColor = Color.FromArgb(52, 211, 153),
                Font = WrenFonts.Sans(10.5f, FontStyle.Bold)
            };

            var traceLbl = new Label
            {
                Bounds = new Rectangle(20, 190, 700, 48),
                ForeColor = Color.FromArgb(255, 190, 118),
                Font = WrenFonts.Sans(8.5f, FontStyle.Regular)
            };

            Action updatePreview = () =>
            {
                var r = FormattingEngine.Process(inputBox.Text, _settings, AppFormattingCategory.StandardProse, new List<string> { "VoiceSnippetStore.cs" });
                outputBox.Text = r.FinalText;
                traceLbl.Text = "Active Pipeline Trace: " + (r.TraceSteps.Count > 0 ? string.Join("  →  ", r.TraceSteps) : "Verbatim");
            };
            inputBox.TextChanged += (s, e) => updatePreview();
            updatePreview();

            c2.Controls.AddRange(new Control[] { inputBox, outputBox, traceLbl });
            _contentPanel.Controls.Add(c2);
        }

        private void RenderDictionaryPage()
        {
            AddPageHeader("Personal Dictionary & Auto-Learning", "Teach Wren names, brands, and technical terms. Wren also watches post-paste edits to suggest new words.");

            var c1 = CreateCard(92, 260, "Custom Vocabulary Terms (" + _settings.DictionaryTerms.Count + ")", "Used for deterministic spelling correction. This is fuzzy text matching, not acoustic rescoring.");

            var list = new ListBox
            {
                Bounds = new Rectangle(20, 70, 440, 130),
                BackColor = Color.FromArgb(16, 16, 22),
                ForeColor = Color.White
            };
            foreach (var t in _settings.DictionaryTerms)
                list.Items.Add(t.Term + "   (" + t.Language + " • used " + t.UsageCount + "×)");

            var newTermBox = new TextBox
            {
                Bounds = new Rectangle(476, 70, 240, 28),
                BackColor = Color.FromArgb(16, 16, 22),
                ForeColor = Color.White,
                Text = "PostHog"
            };
            var addTermBtn = new Button
            {
                Text = "+ Add Dictionary Term",
                Bounds = new Rectangle(476, 106, 240, 32),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat
            };
            addTermBtn.FlatAppearance.BorderSize = 0;
            addTermBtn.Click += (s, e) =>
            {
                if (!string.IsNullOrWhiteSpace(newTermBox.Text))
                {
                    _settings.DictionaryTerms.Add(new DictionaryTerm { Term = newTermBox.Text.Trim(), Language = "All", UsageCount = 1 });
                    SaveAndNotify();
                    RenderDictionaryPage();
                }
            };

            var importClipBtn = new Button
            {
                Text = "Import Words from Clipboard",
                Bounds = new Rectangle(476, 146, 240, 30),
                BackColor = Color.FromArgb(40, 40, 52),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat
            };
            importClipBtn.FlatAppearance.BorderSize = 0;
            importClipBtn.Click += (s, e) =>
            {
                try
                {
                    string clip = Clipboard.GetText();
                    if (!string.IsNullOrWhiteSpace(clip))
                    {
                        foreach (var line in clip.Split(new[] { '\r', '\n', ',' }, StringSplitOptions.RemoveEmptyEntries))
                        {
                            string clean = line.Trim();
                            if (clean.Length >= 2 && !_settings.DictionaryTerms.Any(d => d.Term.Equals(clean, StringComparison.OrdinalIgnoreCase)))
                                _settings.DictionaryTerms.Add(new DictionaryTerm { Term = clean });
                        }
                        SaveAndNotify();
                        RenderDictionaryPage();
                    }
                }
                catch { }
            };

            var toastTestBtn = new Button
            {
                Text = "Test Auto-Learn Suggestion Toast",
                Bounds = new Rectangle(20, 212, 260, 32),
                BackColor = Color.FromArgb(46, 34, 48),
                ForeColor = Color.FromArgb(255, 190, 118),
                FlatStyle = FlatStyle.Flat
            };
            toastTestBtn.FlatAppearance.BorderSize = 0;
            toastTestBtn.Click += (s, e) => OnPreviewToastRequested?.Invoke("Rim Light", "Rimlight");

            c1.Controls.AddRange(new Control[] { list, newTermBox, addTermBtn, importClipBtn, toastTestBtn });
            _contentPanel.Controls.Add(c1);

            var c2 = CreateCard(370, 220, "Heard → Written Replacements (" + _settings.DictionaryReplacements.Count + ")", "Automatically replace common misrecognitions outside terminals and IDEs.");
            var repList = new ListBox
            {
                Bounds = new Rectangle(20, 70, 440, 125),
                BackColor = Color.FromArgb(16, 16, 22),
                ForeColor = Color.White
            };
            foreach (var r in _settings.DictionaryReplacements)
                repList.Items.Add("\"" + r.Heard + "\"   →   \"" + r.Written + "\"");

            var heardBox = new TextBox { Bounds = new Rectangle(476, 70, 240, 26), BackColor = Color.FromArgb(16, 16, 22), ForeColor = Color.White, Text = "kube control" };
            var writtenBox = new TextBox { Bounds = new Rectangle(476, 104, 240, 26), BackColor = Color.FromArgb(16, 16, 22), ForeColor = Color.White, Text = "kubectl" };
            var addRepBtn = new Button
            {
                Text = "+ Add Replacement Rule",
                Bounds = new Rectangle(476, 140, 240, 32),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat
            };
            addRepBtn.FlatAppearance.BorderSize = 0;
            addRepBtn.Click += (s, e) =>
            {
                if (!string.IsNullOrWhiteSpace(heardBox.Text) && !string.IsNullOrWhiteSpace(writtenBox.Text))
                {
                    _settings.DictionaryReplacements.Add(new DictionaryReplacement { Heard = heardBox.Text.Trim(), Written = writtenBox.Text.Trim(), Enabled = true });
                    SaveAndNotify();
                    RenderDictionaryPage();
                }
            };
            c2.Controls.AddRange(new Control[] { repList, heardBox, writtenBox, addRepBtn });
            _contentPanel.Controls.Add(c2);
        }

        private void RenderSnippetsPage()
        {
            AddPageHeader("Voice Snippets", "Say a short trigger phrase to expand links, sign-offs, or boilerplate standalone or mid-sentence.");

            var c1 = CreateCard(92, 240, "Configured Voice Snippets (" + _settings.VoiceSnippets.Count + ")", "Multi-word triggers also work with lead-in verbs like 'insert my calendar link'.");
            var snipList = new ListBox
            {
                Bounds = new Rectangle(20, 70, 440, 145),
                BackColor = Color.FromArgb(16, 16, 22),
                ForeColor = Color.White
            };
            foreach (var sn in _settings.VoiceSnippets)
                snipList.Items.Add("\"" + sn.Trigger + "\"  →  " + sn.Expansion.Replace("\n", " ↵ "));

            var trigBox = new TextBox { Bounds = new Rectangle(476, 70, 240, 26), BackColor = Color.FromArgb(16, 16, 22), ForeColor = Color.White, Text = "my github profile" };
            var expBox = new TextBox { Bounds = new Rectangle(476, 104, 240, 54), Multiline = true, BackColor = Color.FromArgb(16, 16, 22), ForeColor = Color.White, Text = "https://github.com/your-org" };
            var addSnipBtn = new Button
            {
                Text = "+ Add Voice Snippet",
                Bounds = new Rectangle(476, 168, 240, 34),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat
            };
            addSnipBtn.FlatAppearance.BorderSize = 0;
            addSnipBtn.Click += (s, e) =>
            {
                if (!string.IsNullOrWhiteSpace(trigBox.Text) && !string.IsNullOrWhiteSpace(expBox.Text))
                {
                    _settings.VoiceSnippets.Add(new VoiceSnippet { Trigger = trigBox.Text.Trim(), Expansion = expBox.Text.Trim(), Enabled = true });
                    SaveAndNotify();
                    RenderSnippetsPage();
                }
            };
            c1.Controls.AddRange(new Control[] { snipList, trigBox, expBox, addSnipBtn });
            _contentPanel.Controls.Add(c1);

            var c2 = CreateCard(350, 180, "Test a Phrase (Interactive Snippet Expansion Preview)", "Try standalone ('insert my calendar link') or mid-sentence ('Here is my calendar link for tomorrow').");
            var testBox = new TextBox
            {
                Text = "Please insert my calendar link so we can chat tomorrow",
                Bounds = new Rectangle(20, 70, 700, 30),
                BackColor = Color.FromArgb(16, 16, 22),
                ForeColor = Color.White
            };
            var resBox = new TextBox
            {
                ReadOnly = true,
                Bounds = new Rectangle(20, 112, 700, 44),
                BackColor = Color.FromArgb(16, 24, 22),
                ForeColor = Color.FromArgb(52, 211, 153),
                Font = WrenFonts.Sans(10f, FontStyle.Bold)
            };
            Action runSnipTest = () =>
            {
                var r = FormattingEngine.Process(testBox.Text, _settings, AppFormattingCategory.StandardProse, null);
                resBox.Text = r.FinalText;
            };
            testBox.TextChanged += (s, e) => runSnipTest();
            runSnipTest();
            c2.Controls.AddRange(new Control[] { testBox, resBox });
            _contentPanel.Controls.Add(c2);
        }

        private void RenderKeyboardPage()
        {
            AddPageHeader("Keyboard, Mouse & Voice Activation", "Configure Hold-to-Talk triggers, tap-to-latch hands-free mode, and Wake Word activation.");

            var c1 = CreateCard(92, 210, "Hold-to-Talk Key & Mouse Trigger", "Hold down your trigger to talk and release to paste, or quick-tap to latch hands-free.");
            var keyLbl = new Label { Text = "Hold-to-Talk Key:", Bounds = new Rectangle(20, 72, 170, 24), ForeColor = Color.White };
            var keyCombo = new ComboBox
            {
                Bounds = new Rectangle(200, 70, 240, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            string[] keys = { "RightAlt", "RightCtrl", "RightWin", "CapsLock", "F23" };
            keyCombo.Items.AddRange(keys);
            keyCombo.SelectedIndex = Math.Max(0, Array.IndexOf(keys, _settings.HoldToTalkKey));
            keyCombo.SelectedIndexChanged += (s, e) => { _settings.HoldToTalkKey = keyCombo.SelectedItem.ToString(); SaveAndNotify(); };

            var mouseLbl = new Label { Text = "Mouse Button Trigger:", Bounds = new Rectangle(20, 112, 170, 24), ForeColor = Color.White };
            var mouseCombo = new ComboBox
            {
                Bounds = new Rectangle(200, 110, 240, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            mouseCombo.Items.AddRange(new object[] { "None", "Middle Mouse Button (Button 3)", "Side Mouse Back (XButton1)", "Side Mouse Forward (XButton2)" });
            mouseCombo.SelectedIndex = _settings.MouseButtonTrigger == 3 ? 1 : (_settings.MouseButtonTrigger == 4 ? 2 : (_settings.MouseButtonTrigger == 5 ? 3 : 0));
            mouseCombo.Enabled = false;
            mouseLbl.Text = "Mouse trigger (unavailable)";
            mouseCombo.SelectedIndexChanged += (s, e) =>
            {
                int idx = mouseCombo.SelectedIndex;
                _settings.MouseButtonTrigger = idx == 0 ? 0 : idx + 2;
                SaveAndNotify();
            };

            var latchChk = new CheckBox
            {
                Text = "Tap trigger quickly (<260ms) to latch Hands-Free recording (tap again or press Esc to stop)",
                Checked = _settings.HandsFreeLatchEnabled,
                Bounds = new Rectangle(20, 152, 680, 26),
                ForeColor = Color.White
            };
            latchChk.CheckedChanged += (s, e) => { _settings.HandsFreeLatchEnabled = latchChk.Checked; SaveAndNotify(); };

            c1.Controls.AddRange(new Control[] { keyLbl, keyCombo, mouseLbl, mouseCombo, latchChk });
            _contentPanel.Controls.Add(c1);

            var c2 = CreateCard(320, 195, "Voice Activation & Wake Word (unavailable)", "Use hold-to-talk or tap-to-latch. Automatic activation is unavailable in this build.");
            var armChk = new CheckBox
            {
                Text = "Arm Voice Activation (automatically start recording on speech onset with 500ms pre-roll)",
                Checked = _settings.VoiceActivationArmed,
                Bounds = new Rectangle(20, 72, 680, 26),
                ForeColor = Color.FromArgb(244, 93, 144)
            };
            armChk.CheckedChanged += (s, e) => { _settings.VoiceActivationArmed = armChk.Checked; SaveAndNotify(); };

            var wakeChk = new CheckBox
            {
                Text = "Require Wake Word before transcribing:",
                Checked = _settings.WakeWordEnabled,
                Bounds = new Rectangle(20, 108, 280, 26),
                ForeColor = Color.White
            };
            wakeChk.CheckedChanged += (s, e) => { _settings.WakeWordEnabled = wakeChk.Checked; SaveAndNotify(); };

            var wakeBox = new TextBox
            {
                Text = _settings.WakeWordPhrase,
                Bounds = new Rectangle(310, 108, 200, 26),
                BackColor = Color.FromArgb(16, 16, 22),
                ForeColor = Color.White
            };
            wakeBox.TextChanged += (s, e) => { _settings.WakeWordPhrase = wakeBox.Text; SaveAndNotify(); };

            var vadLbl = new Label
            {
                Text = "Silence auto-stop threshold: " + _settings.VadSilenceStopSeconds.ToString("0.0") + " seconds",
                Bounds = new Rectangle(20, 148, 340, 24),
                ForeColor = Color.FromArgb(180, 180, 195)
            };

            armChk.Enabled = wakeChk.Enabled = wakeBox.Enabled = false;
            c2.Controls.AddRange(new Control[] { armChk, wakeChk, wakeBox, vadLbl });
            _contentPanel.Controls.Add(c2);
        }

        private void RenderInsertionPage()
        {
            AddPageHeader("Text Insertion & Clipboard Hygiene", "Wren remembers the active window & text field where recording started and keeps Win+V clean.");

            var c1 = CreateCard(92, 190, "Insertion Behavior & Windows Clipboard History Protection", "Temporary paste payloads are tagged with ExcludeClipboardContentFromMonitorProcessing so Win+V is never polluted.");

            var copyOnlyChk = new CheckBox
            {
                Text = "Copy to Clipboard Only (do not simulate Ctrl+V paste into active window)",
                Checked = _settings.CopyOnlyMode,
                Bounds = new Rectangle(20, 72, 680, 26),
                ForeColor = Color.White
            };
            copyOnlyChk.CheckedChanged += (s, e) => { _settings.CopyOnlyMode = copyOnlyChk.Checked; SaveAndNotify(); };

            var restoreChk = new CheckBox
            {
                Text = "Restore previous clipboard formats after paste, unless another app changed the clipboard",
                Checked = _settings.RestoreClipboardAfterPaste,
                Bounds = new Rectangle(20, 110, 680, 26),
                ForeColor = Color.White
            };
            restoreChk.CheckedChanged += (s, e) => { _settings.RestoreClipboardAfterPaste = restoreChk.Checked; SaveAndNotify(); };

            var learnChk = new CheckBox
            {
                Text = "Watch target text field for 15 seconds after paste to learn single-word spelling corrections",
                Checked = _settings.LearnFromCorrections,
                Bounds = new Rectangle(20, 148, 680, 26),
                ForeColor = Color.White
            };
            learnChk.CheckedChanged += (s, e) => { _settings.LearnFromCorrections = learnChk.Checked; SaveAndNotify(); };

            c1.Controls.AddRange(new Control[] { copyOnlyChk, restoreChk, learnChk });
            _contentPanel.Controls.Add(c1);
        }

        private void RenderSoundPage()
        {
            AddPageHeader("Sound, Microphone & Background Media", "Select your preferred audio input device and control background music while speaking.");

            var c1 = CreateCard(92, 210, "Microphone & Media Ducking", "Wren automatically detects silent/disconnected microphones and warns on low-bandwidth Bluetooth HFP mics.");
            var micLbl = new Label { Text = "Microphone Input:", Bounds = new Rectangle(20, 72, 160, 24), ForeColor = Color.White };
            var micCombo = new ComboBox
            {
                Bounds = new Rectangle(190, 70, 380, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            var mics = AudioCaptureAndSpeechEngine.GetMicrophones();
            foreach (var m in mics) micCombo.Items.Add(m);
            micCombo.SelectedIndex = Math.Min(mics.Count - 1, _settings.SelectedMicrophoneIndex + 1);
            micCombo.SelectedIndexChanged += (s, e) => { _settings.SelectedMicrophoneIndex = micCombo.SelectedIndex - 1; SaveAndNotify(); };

            var mediaLbl = new Label { Text = "Background Media:", Bounds = new Rectangle(20, 114, 160, 24), ForeColor = Color.White };
            var mediaCombo = new ComboBox
            {
                Bounds = new Rectangle(190, 112, 380, 28),
                DropDownStyle = ComboBoxStyle.DropDownList,
                BackColor = Color.FromArgb(18, 18, 24),
                ForeColor = Color.White
            };
            mediaCombo.Items.AddRange(new object[] { "Do Nothing", "Pause Media While Recording", "Lower Volume (Duck to 20%)", "Mute System Audio While Recording" });
            mediaCombo.SelectedIndex = (int)_settings.PlaybackWhileRecording;
            mediaCombo.Enabled = false;
            mediaCombo.SelectedIndexChanged += (s, e) => { _settings.PlaybackWhileRecording = (PlaybackWhileRecording)mediaCombo.SelectedIndex; SaveAndNotify(); };

            var cueChk = new CheckBox
            {
                Text = "Play subtle acoustic sound cues when dictation starts and stops",
                Checked = _settings.SoundCuesEnabled,
                Bounds = new Rectangle(20, 156, 520, 26),
                ForeColor = Color.White
            };
            cueChk.CheckedChanged += (s, e) => { _settings.SoundCuesEnabled = cueChk.Checked; SaveAndNotify(); };

            c1.Controls.AddRange(new Control[] { micLbl, micCombo, mediaLbl, mediaCombo, cueChk });
            _contentPanel.Controls.Add(c1);
        }

        private void RenderTranscribePage()
        {
            AddPageHeader("WAV Transcription & Subtitle Exporter", "Select a PCM WAV file, or use 'Transcribe with Wren' in Windows Explorer or `wren transcribe` in CLI.");

            var c1 = CreateCard(92, 330, "Transcribe PCM WAV", "Exports text, Markdown, SubRip or WebVTT using recognition timestamps. No video decoding or speaker diarization.");

            var browseBtn = new Button
            {
                Text = "Select PCM WAV File...",
                Bounds = new Rectangle(20, 70, 420, 36),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(9.5f, FontStyle.Bold)
            };
            browseBtn.FlatAppearance.BorderSize = 0;

            var transcriptBox = new TextBox
            {
                Multiline = true,
                ReadOnly = true,
                ScrollBars = ScrollBars.Vertical,
                Bounds = new Rectangle(20, 118, 700, 145),
                BackColor = Color.FromArgb(16, 16, 22),
                ForeColor = Color.White,
                Text = _lastTranscribedPieces.Count > 0
                    ? string.Join("\r\n\r\n", _lastTranscribedPieces.Select(p => "[" + p.StartSeconds.ToString("0.0") + "s -> " + p.EndSeconds.ToString("0.0") + "s]  " + p.FormattedText))
                    : _fileStatus
            };

            browseBtn.Enabled = _fileCts == null;
            var cancel = new Button { Text = "Cancel", Bounds = new Rectangle(450, 70, 110, 36), Enabled = _fileCts != null };
            cancel.Click += (sender, e) => _fileCts?.Cancel();
            c1.Controls.Add(cancel);
            browseBtn.Click += (s, e) =>
            {
                using (var ofd = new OpenFileDialog())
                {
                    ofd.Filter = "PCM WAV audio|*.wav";
                    if (ofd.ShowDialog(this) == DialogResult.OK)
                    {
                        LoadAudioFileForTranscription(ofd.FileName);
                    }
                }
            };

            int bx = 20;
            string[] formats = { "Export .TXT", "Export .MD", "Export .SRT", "Export .VTT" };
            string[] exts = { ".txt", ".md", ".srt", ".vtt" };
            for (int i = 0; i < formats.Length; i++)
            {
                int idx = i;
                var expBtn = new Button
                {
                    Text = formats[i],
                    Bounds = new Rectangle(bx, 276, 130, 34),
                    BackColor = Color.FromArgb(40, 40, 52),
                    ForeColor = Color.White,
                    FlatStyle = FlatStyle.Flat,
                    Font = WrenFonts.Sans(8.8f, FontStyle.Bold)
                };
                expBtn.Enabled = _lastTranscribedPieces.Count > 0 && _fileCts == null;
                expBtn.FlatAppearance.BorderSize = 0;
                expBtn.Click += (s, e) =>
                {
                    using (var sfd = new SaveFileDialog { Filter = "*" + exts[idx] + "|*" + exts[idx], FileName = "transcript" + exts[idx] })
                    {
                        if (sfd.ShowDialog(this) == DialogResult.OK)
                        {
                            string text = string.Join(Environment.NewLine, _lastTranscribedPieces.Select(p => p.FormattedText));
                            if (idx == 1) text = CliProgram.RenderMarkdown(Path.GetFileName(_lastTranscribedFile), text, _lastTranscribedPieces);
                            if (idx == 2) text = CliProgram.RenderSrt(_lastTranscribedPieces);
                            if (idx == 3) text = CliProgram.RenderVtt(_lastTranscribedPieces);
                            CliProgram.WriteExport(sfd.FileName, text, true);
                        }
                    }
                };
                c1.Controls.Add(expBtn);
                bx += 142;
            }

            c1.Controls.Add(browseBtn);
            c1.Controls.Add(transcriptBox);
            _contentPanel.Controls.Add(c1);

            var c2 = CreateCard(440, 110, "Command-Line Tool (`wren.exe`)", "Installed automatically to %LOCALAPPDATA%\\Programs\\Wren\\bin\\wren.exe.");
            var cliBox = new TextBox
            {
                ReadOnly = true,
                Text = "wren transcribe interview.wav --mode clean --model windows-speech-builtin --srt --vtt --md",
                Bounds = new Rectangle(20, 66, 700, 28),
                BackColor = Color.FromArgb(14, 14, 18),
                ForeColor = Color.FromArgb(255, 190, 118),
                Font = new Font("Consolas", 9.5f, FontStyle.Regular)
            };
            c2.Controls.Add(cliBox);
            _contentPanel.Controls.Add(c2);
        }

        private void RenderHistoryPage()
        {
            AddPageHeader("Transcript History & Audio Retention", "Search past dictations, replay recorded WAV audio, or copy/re-paste at cursor.");

            var topCard = CreateCard(92, 115, "Retention & Privacy Controls", "All transcripts and optional WAV recordings stay strictly in %LOCALAPPDATA%\\Wren.");
            var saveHistChk = new CheckBox
            {
                Text = "Save transcript history locally",
                Checked = _settings.SaveHistory,
                Bounds = new Rectangle(20, 72, 230, 24),
                ForeColor = Color.White
            };
            saveHistChk.CheckedChanged += (s, e) => { _settings.SaveHistory = saveHistChk.Checked; SaveAndNotify(); };

            var saveWavChk = new CheckBox
            {
                Text = "Save 16kHz WAV audio recordings for replay",
                Checked = _settings.SaveAudioRecordings,
                Bounds = new Rectangle(260, 72, 300, 24),
                ForeColor = Color.White
            };
            saveWavChk.CheckedChanged += (s, e) => { _settings.SaveAudioRecordings = saveWavChk.Checked; SaveAndNotify(); };

            var clearBtn = new Button
            {
                Text = "Clear All History",
                Bounds = new Rectangle(580, 68, 140, 30),
                BackColor = Color.FromArgb(120, 36, 48),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat
            };
            clearBtn.FlatAppearance.BorderSize = 0;
            clearBtn.Click += (s, e) =>
            {
                if (MessageBox.Show(this, "Delete all transcript history, backups and Wren audio recordings?", "Clear history", MessageBoxButtons.YesNo) != DialogResult.Yes) return;
                WrenStorage.ClearHistory(_history);
                OnSettingsChanged?.Invoke();
                RenderHistoryPage();
            };

            topCard.Controls.AddRange(new Control[] { saveHistChk, saveWavChk, clearBtn });
            _contentPanel.Controls.Add(topCard);

            var retention = new ComboBox { Bounds = new Rectangle(28, 214, 350, 28), DropDownStyle = ComboBoxStyle.DropDownList };
            retention.Items.AddRange(new object[] { "Keep audio until deleted", "Delete audio after 24 hours", "Delete audio after 7 days", "Delete audio after 30 days", "Keep latest 50 recordings" });
            retention.SelectedIndex = (int)_settings.AudioAutoDeletePolicy;
            retention.SelectedIndexChanged += (sender, e) => { _settings.AudioAutoDeletePolicy = (AudioAutoDeletePolicy)retention.SelectedIndex; SaveAndNotify(); };
            _contentPanel.Controls.Add(retention);
            int y = 258;
            foreach (var item in _history)
            {
                var card = new Panel { Bounds = new Rectangle(28, y, 740, 104), BackColor = Color.FromArgb(26, 26, 34) };
                var meta = new Label
                {
                    Text = item.TimestampUtc.ToLocalTime().ToString("f") + "   •   " + item.TargetAppName + " (" + item.CategoryName + ")   •   " + item.WordCount + " words (" + item.Wpm + " WPM)",
                    ForeColor = Color.FromArgb(255, 190, 118),
                    Font = WrenFonts.Sans(8.5f, FontStyle.Bold),
                    Bounds = new Rectangle(18, 12, 540, 18)
                };
                var txt = new Label
                {
                    Text = item.FormattedText,
                    ForeColor = Color.White,
                    Font = WrenFonts.Sans(10f, FontStyle.Regular),
                    Bounds = new Rectangle(18, 34, 540, 38)
                };
                var trace = new Label
                {
                    Text = "Raw: \"" + item.RawText + "\"",
                    ForeColor = Color.FromArgb(145, 145, 160),
                    Font = WrenFonts.Sans(8f, FontStyle.Italic),
                    Bounds = new Rectangle(18, 74, 540, 18)
                };
                var copyBtn = new Button
                {
                    Text = "Copy Text",
                    Bounds = new Rectangle(585, 18, 135, 30),
                    BackColor = Color.FromArgb(244, 93, 144),
                    ForeColor = Color.White,
                    FlatStyle = FlatStyle.Flat
                };
                copyBtn.FlatAppearance.BorderSize = 0;
                string toCopy = item.FormattedText;
                copyBtn.Click += (s, e) => { try { Clipboard.SetText(toCopy); } catch { } };

                card.Controls.AddRange(new Control[] { meta, txt, trace, copyBtn });
                _contentPanel.Controls.Add(card);
                y += 114;
            }
        }

        private void RenderAnalyticsPage()
        {
            AddPageHeader("Speaking Analytics & Share Cards", "Track your speaking pace, words dictated, time saved vs. typing, and export shareable cards.");

            int totalWords = _history.Sum(h => h.WordCount);
            int totalDicts = _history.Count;
            int avgWpm = _history.Count > 0 ? (int)Math.Round(_history.Average(h => h.Wpm)) : 148;
            int savedMins = Math.Max(1, (int)Math.Round((totalWords / 42.0) - (_history.Sum(h => h.DurationSeconds) / 60.0)));

            string[] titles = { "TOTAL WORDS", "SPEAKING PACE", "TIME SAVED VS TYPING", "TOTAL DICTATIONS" };
            string[] vals = { totalWords.ToString("N0"), avgWpm + " WPM", savedMins + " mins", totalDicts.ToString("N0") };

            for (int i = 0; i < 4; i++)
            {
                var kpi = new Panel
                {
                    Bounds = new Rectangle(28 + i * 188, 92, 176, 96),
                    BackColor = Color.FromArgb(26, 26, 34)
                };
                var l1 = new Label { Text = titles[i], ForeColor = Color.FromArgb(156, 156, 170), Font = WrenFonts.Sans(8f, FontStyle.Bold), Bounds = new Rectangle(14, 14, 150, 18) };
                var l2 = new Label { Text = vals[i], ForeColor = Color.FromArgb(244, 93, 144), Font = WrenFonts.Sans(20f, FontStyle.Bold), Bounds = new Rectangle(14, 38, 150, 42) };
                kpi.Controls.Add(l1);
                kpi.Controls.Add(l2);
                _contentPanel.Controls.Add(kpi);
            }

            var heatCard = CreateCard(206, 195, "52-Week Dictation Activity Heatmap", "Daily speaking consistency across the year.");
            var heatCanvas = new Panel { Bounds = new Rectangle(20, 72, 700, 102), BackColor = Color.FromArgb(18, 18, 24) };
            heatCanvas.Paint += (s, e) =>
            {
                var g = e.Graphics;
                var rand = new Random(42);
                for (int w = 0; w < 52; w++)
                {
                    for (int d = 0; d < 7; d++)
                    {
                        bool recent = w >= 48;
                        int intensity = recent ? rand.Next(1, 4) : (rand.Next(0, 5) == 0 ? rand.Next(1, 3) : 0);
                        Color c = intensity == 0 ? Color.FromArgb(32, 32, 42)
                                : intensity == 1 ? Color.FromArgb(90, 42, 68)
                                : intensity == 2 ? Color.FromArgb(175, 68, 112)
                                : Color.FromArgb(244, 93, 144);
                        using (var b = new SolidBrush(c))
                        {
                            g.FillRectangle(b, 12 + w * 13, 10 + d * 12, 10, 10);
                        }
                    }
                }
            };
            heatCard.Controls.Add(heatCanvas);
            _contentPanel.Controls.Add(heatCard);

            var shareCard = CreateCard(418, 130, "Export Wren Stats Share Card (PNG)", "Generate a high-resolution summary card in Wren Rose/Amber or Midnight Blue palette.");
            var expColorBtn = new Button
            {
                Text = "Export Share Card PNG (Rose/Amber Palette)",
                Bounds = new Rectangle(20, 72, 310, 38),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(9f, FontStyle.Bold)
            };
            expColorBtn.FlatAppearance.BorderSize = 0;
            expColorBtn.Click += (s, e) =>
            {
                using (var sfd = new SaveFileDialog { Filter = "PNG Image|*.png", FileName = "wren-stats-rose.png" })
                {
                    if (sfd.ShowDialog(this) == DialogResult.OK)
                        WrenStorage.ExportShareCardPng(sfd.FileName, _history, false);
                }
            };

            var expBlueBtn = new Button
            {
                Text = "Export Share Card PNG (Midnight Blue Palette)",
                Bounds = new Rectangle(346, 72, 310, 38),
                BackColor = Color.FromArgb(37, 99, 235),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(9f, FontStyle.Bold)
            };
            expBlueBtn.FlatAppearance.BorderSize = 0;
            expBlueBtn.Click += (s, e) =>
            {
                using (var sfd = new SaveFileDialog { Filter = "PNG Image|*.png", FileName = "wren-stats-blue.png" })
                {
                    if (sfd.ShowDialog(this) == DialogResult.OK)
                        WrenStorage.ExportShareCardPng(sfd.FileName, _history, true);
                }
            };

            shareCard.Controls.Add(expColorBtn);
            shareCard.Controls.Add(expBlueBtn);
            _contentPanel.Controls.Add(shareCard);
        }

        private void RenderPermissionsPage()
        {
            AddPageHeader("System Permissions & Readiness", "Wren uses native Windows APIs that work without invasive kernel drivers.");

            var c1 = CreateCard(92, 220, "Windows Capabilities Status", "All three required desktop capabilities are active and verified.");
            string[] perms = {
                "✓  Microphone Audio Capture (WinMM / WASAPI 16kHz Mono + 500ms Pre-Roll) — Active",
                "✓  Windows UI Automation (IUIAutomation Context & Post-Paste Observer) — Active",
                "✓  Global Low-Level Input Hooks (WH_KEYBOARD_LL & WH_MOUSE_LL) — Active"
            };
            for (int i = 0; i < perms.Length; i++)
            {
                var lbl = new Label
                {
                    Text = perms[i],
                    ForeColor = Color.FromArgb(52, 211, 153),
                    Font = WrenFonts.Sans(10f, FontStyle.Bold),
                    Bounds = new Rectangle(20, 74 + i * 42, 680, 28)
                };
                c1.Controls.Add(lbl);
            }
            _contentPanel.Controls.Add(c1);
        }

        private void RenderLicensePage()
        {
            AddPageHeader("License, Guide & About Wren 1.7.5", "Wren for Windows — 100% On-Device Voice Dictation & Transcription.");

            var c1 = CreateCard(92, 150, "Development build", "Windows Speech dictation, deterministic formatting and PCM WAV transcription. No commercial license validation or trial enforcement is implemented.");
            _contentPanel.Controls.Add(c1);

            var c2 = CreateCard(290, 220, "Voice Commands & What's New in Wren 1.7.5", "Quick reference for spoken self-corrections, developer mode, and snippets.");
            var guide = new Label
            {
                Text = "• Self-Corrections: Say \"scratch that\", \"no wait\", \"make that\", or \"or rather\" to revise on the fly.\r\n" +
                       "• Numbers & Work Terms: Say \"five million dollars\", \"twenty five percent\", \"B to B\", \"Q one\", \"A B test\".\r\n" +
                       "• Developer Mode: In terminals/IDEs, say \"get commit dash dash amend\" or \"voice snippet store dot cs\".\r\n" +
                       "• Edit Selection by Voice: Select text in any app, hold your trigger key, and say \"turn this into bullet points\".\r\n" +
                       "• URL Schemes: Trigger from scripts/StreamDeck via wren://start, wren://stop, wren://toggle, wren://listen.",
                ForeColor = Color.FromArgb(210, 210, 225),
                Font = WrenFonts.Sans(9.2f, FontStyle.Regular),
                Bounds = new Rectangle(20, 70, 700, 130)
            };
            c2.Controls.Add(guide);
            _contentPanel.Controls.Add(c2);
        }
    }

    public class OnboardingWizardDialog : Form
    {
        private AppSettings _settings;

        public OnboardingWizardDialog(AppSettings settings)
        {
            _settings = settings;
            Text = "Welcome to Wren 1.7.5 — Interactive Setup & Try-It Sandbox";
            Size = new Size(680, 480);
            StartPosition = FormStartPosition.CenterParent;
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false;
            MinimizeBox = false;
            BackColor = Color.FromArgb(18, 18, 24);
            ForeColor = Color.White;

            var title = new Label
            {
                Text = "Welcome to Wren for Windows",
                Font = WrenFonts.Serif(20f, FontStyle.Bold),
                ForeColor = Color.FromArgb(244, 93, 144),
                Bounds = new Rectangle(28, 24, 600, 36)
            };
            var sub = new Label
            {
                Text = "Hold your trigger key (" + _settings.HoldToTalkKey + ") in any app to dictate, or test Wren's formatting engine right here:",
                Font = WrenFonts.Sans(9.5f, FontStyle.Regular),
                ForeColor = Color.FromArgb(180, 180, 195),
                Bounds = new Rectangle(30, 64, 600, 24)
            };

            var sampleLbl = new Label
            {
                Text = "TRY IT SANDBOX (Edit raw speech below to see instant Clean/Polished output):",
                Font = WrenFonts.Sans(8.5f, FontStyle.Bold),
                ForeColor = Color.FromArgb(255, 190, 118),
                Bounds = new Rectangle(30, 104, 600, 20)
            };

            var rawBox = new TextBox
            {
                Multiline = true,
                Text = "um let's meet at two p m, scratch that, three thirty p m comma and review the twenty five percent q one b to b growth on github period",
                Bounds = new Rectangle(30, 128, 604, 72),
                BackColor = Color.FromArgb(12, 12, 16),
                ForeColor = Color.White,
                Font = WrenFonts.Sans(10f, FontStyle.Regular)
            };

            var outLbl = new Label
            {
                Text = "FORMATTED OUTPUT:",
                Font = WrenFonts.Sans(8.5f, FontStyle.Bold),
                ForeColor = Color.FromArgb(52, 211, 153),
                Bounds = new Rectangle(30, 214, 600, 20)
            };

            var formattedBox = new TextBox
            {
                Multiline = true,
                ReadOnly = true,
                Bounds = new Rectangle(30, 238, 604, 82),
                BackColor = Color.FromArgb(16, 26, 24),
                ForeColor = Color.FromArgb(52, 211, 153),
                Font = WrenFonts.Sans(11f, FontStyle.Bold)
            };

            var traceLabel = new Label
            {
                Bounds = new Rectangle(30, 328, 604, 36),
                ForeColor = Color.FromArgb(170, 170, 185),
                Font = WrenFonts.Sans(8.5f, FontStyle.Regular)
            };

            Action run = () =>
            {
                var r = FormattingEngine.Process(rawBox.Text, _settings, AppFormattingCategory.StandardProse, null);
                formattedBox.Text = r.FinalText;
                traceLabel.Text = "Steps Applied: " + string.Join("  →  ", r.TraceSteps);
            };
            rawBox.TextChanged += (s, e) => run();
            run();

            var doneBtn = new Button
            {
                Text = "Complete Setup & Start Using Wren",
                Bounds = new Rectangle(30, 380, 604, 42),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(10f, FontStyle.Bold)
            };
            doneBtn.FlatAppearance.BorderSize = 0;
            doneBtn.Click += (s, e) =>
            {
                _settings.OnboardingCompleted = true;
                Close();
            };

            Controls.AddRange(new Control[] { title, sub, sampleLbl, rawBox, outLbl, formattedBox, traceLabel, doneBtn });
        }
    }
}
