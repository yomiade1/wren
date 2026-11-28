using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Linq;
using System.Windows.Forms;

namespace WrenWindows
{
    public class RecordingHudForm : Form
    {
        private AppSettings _settings;
        private float[] _spectrum = new float[24];
        private string _liveText = "Listening... speak naturally";
        private string _categoryBadge = "Polished • Standard prose";
        private bool _isRecording;
        private bool _isReviewMode;
        private bool _isPeekExpanded;
        private string _lastDictationText = "";
        private TextBox _reviewBox;
        private System.Windows.Forms.Timer _animTimer;
        private double _phase;

        public event Action OnFinishRequested;
        public event Action OnCancelRequested;
        public event Action<string> OnReviewApproved;
        public event Action<string> OnPeekPasteRequested;

        private Rectangle _doneBtnRect;
        private Rectangle _cancelBtnRect;
        private Rectangle _peekCopyRect;
        private Rectangle _peekPasteRect;

        public RecordingHudForm(AppSettings settings)
        {
            _settings = settings;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            StartPosition = FormStartPosition.Manual;
            DoubleBuffered = true;
            BackColor = Color.FromArgb(14, 14, 18);

            _reviewBox = new TextBox
            {
                Multiline = true,
                Visible = false,
                BackColor = Color.FromArgb(24, 24, 32),
                ForeColor = Color.FromArgb(245, 245, 247),
                BorderStyle = BorderStyle.FixedSingle,
                Font = WrenFonts.Sans(10.5f, FontStyle.Regular)
            };
            _reviewBox.KeyDown += (s, e) =>
            {
                if (e.KeyCode == Keys.Enter && !e.Shift)
                {
                    e.SuppressKeyPress = true;
                    string txt = _reviewBox.Text;
                    HideHud();
                    OnReviewApproved?.Invoke(txt);
                }
                else if (e.KeyCode == Keys.Escape)
                {
                    e.SuppressKeyPress = true;
                    HideHud();
                    OnCancelRequested?.Invoke();
                }
            };
            Controls.Add(_reviewBox);

            _animTimer = new System.Windows.Forms.Timer { Interval = 33 };
            _animTimer.Tick += (s, e) =>
            {
                _phase += 0.22;
                if (_isRecording)
                {
                    for (int i = 0; i < _spectrum.Length; i++)
                    {
                        float wave = (float)(0.18 + 0.14 * Math.Sin(_phase + i * 0.45));
                        if (_spectrum[i] < wave) _spectrum[i] = wave;
                        else _spectrum[i] *= 0.86f;
                    }
                    Invalidate();
                }
                else if (_settings.VoiceActivationArmed)
                {
                    Invalidate();
                }
            };
            _animTimer.Start();

            MouseMove += OnHudMouseMove;
            MouseLeave += (s, e) =>
            {
                if (!_isRecording && !_isReviewMode && _isPeekExpanded)
                {
                    _isPeekExpanded = false;
                    RepositionAndResize();
                }
            };
            MouseClick += OnHudMouseClick;

            RepositionAndResize();
        }

        protected override bool ShowWithoutActivation => !_isReviewMode;

        protected override CreateParams CreateParams
        {
            get
            {
                var cp = base.CreateParams;
                const int WS_EX_TOOLWINDOW = 0x00000080;
                const int WS_EX_TOPMOST = 0x00000008;
                const int WS_EX_NOACTIVATE = 0x08000000;
                cp.ExStyle |= WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
                if (!_isReviewMode) cp.ExStyle |= WS_EX_NOACTIVATE;
                return cp;
            }
        }

        public void UpdateSettings(AppSettings settings, string lastDictation)
        {
            _settings = settings;
            _lastDictationText = lastDictation ?? "";
            RepositionAndResize();
            Invalidate();
        }

        public void ShowRecording(string categoryBadge)
        {
            _isRecording = true;
            _isReviewMode = false;
            _isPeekExpanded = false;
            _reviewBox.Visible = false;
            _categoryBadge = categoryBadge;
            _liveText = "Listening... speak naturally (" + _settings.SpokenLanguage.ToUpperInvariant() + ")";
            RepositionAndResize();
            if (!Visible) Show();
            Invalidate();
        }

        public void UpdateLiveSpectrum(float[] bars)
        {
            if (InvokeRequired)
            {
                BeginInvoke(new Action(() => UpdateLiveSpectrum(bars)));
                return;
            }
            if (bars != null && bars.Length == _spectrum.Length)
            {
                for (int i = 0; i < _spectrum.Length; i++)
                {
                    _spectrum[i] = Math.Max(_spectrum[i] * 0.5f, bars[i]);
                }
                Invalidate();
            }
        }

        public void UpdateLiveCaption(string partialText)
        {
            if (InvokeRequired)
            {
                BeginInvoke(new Action(() => UpdateLiveCaption(partialText)));
                return;
            }
            if (!string.IsNullOrWhiteSpace(partialText))
            {
                _liveText = partialText;
                Invalidate();
            }
        }

        public void ShowReviewBeforeInsert(string formattedText)
        {
            if (InvokeRequired)
            {
                BeginInvoke(new Action(() => ShowReviewBeforeInsert(formattedText)));
                return;
            }
            _isRecording = false;
            _isReviewMode = true;
            RepositionAndResize();
            _reviewBox.Text = formattedText;
            _reviewBox.Bounds = new Rectangle(18, 42, Width - 36, Height - 84);
            _reviewBox.Visible = true;
            if (!Visible) Show();
            Activate();
            _reviewBox.Focus();
            _reviewBox.SelectionStart = _reviewBox.Text.Length;
            Invalidate();
        }

        public void HideHud()
        {
            if (InvokeRequired)
            {
                BeginInvoke(new Action(HideHud));
                return;
            }
            _isRecording = false;
            _isReviewMode = false;
            _isPeekExpanded = false;
            _reviewBox.Visible = false;
            if (_settings.HudStyle == HudStyle.TopEdgeStage && (_settings.TopEdgePeekEnabled || _settings.VoiceActivationArmed))
            {
                RepositionAndResize();
                if (!Visible) Show();
                Invalidate();
            }
            else
            {
                Hide();
            }
        }

        public void RepositionAndResize()
        {
            Rectangle screen = Screen.PrimaryScreen.WorkingArea;
            Rectangle fullScreen = Screen.PrimaryScreen.Bounds;

            int w = 430;
            int h = 92;
            if (_settings.HudSize == StageSizeOption.Compact) { w = 360; h = 68; }
            else if (_settings.HudSize == StageSizeOption.Large) { w = 510; h = 122; }

            if (_isReviewMode) { w = 480; h = 156; }
            else if (!_isRecording)
            {
                if (_isPeekExpanded) { w = 410; h = 84; }
                else if (_settings.HudStyle == HudStyle.TopEdgeStage && (_settings.TopEdgePeekEnabled || _settings.VoiceActivationArmed))
                {
                    w = _settings.VoiceActivationArmed ? 150 : 120;
                    h = _settings.VoiceActivationArmed ? 22 : 6;
                }
            }

            int x = fullScreen.Left + (fullScreen.Width - w) / 2;
            int y = fullScreen.Top;

            if (_settings.HudStyle == HudStyle.Floating)
            {
                int margin = 24;
                switch (_settings.FloatingPosition)
                {
                    case FloatingPosition.TopLeft: x = screen.Left + margin; y = screen.Top + margin; break;
                    case FloatingPosition.TopCenter: x = screen.Left + (screen.Width - w) / 2; y = screen.Top + margin; break;
                    case FloatingPosition.TopRight: x = screen.Right - w - margin; y = screen.Top + margin; break;
                    case FloatingPosition.BottomLeft: x = screen.Left + margin; y = screen.Bottom - h - margin; break;
                    case FloatingPosition.BottomCenter: x = screen.Left + (screen.Width - w) / 2; y = screen.Bottom - h - margin; break;
                    case FloatingPosition.BottomRight: x = screen.Right - w - margin; y = screen.Bottom - h - margin; break;
                }
            }

            Bounds = new Rectangle(x, y, w, h);
            ApplyRoundedRegion();
        }

        private void ApplyRoundedRegion()
        {
            using (var path = new GraphicsPath())
            {
                int r = _settings.HudStyle == HudStyle.TopEdgeStage && Top == 0 ? 16 : 20;
                if (_settings.HudStyle == HudStyle.TopEdgeStage && Top == 0)
                {
                    path.AddLine(0, 0, Width, 0);
                    path.AddLine(Width, 0, Width, Height - r);
                    path.AddArc(Width - r * 2, Height - r * 2, r * 2, r * 2, 0, 90);
                    path.AddLine(Width - r, Height, r, Height);
                    path.AddArc(0, Height - r * 2, r * 2, r * 2, 90, 90);
                    path.CloseFigure();
                }
                else
                {
                    int d = Math.Min(Height, r * 2);
                    path.AddArc(0, 0, d, d, 180, 90);
                    path.AddArc(Width - d, 0, d, d, 270, 90);
                    path.AddArc(Width - d, Height - d, d, d, 0, 90);
                    path.AddArc(0, Height - d, d, d, 90, 90);
                    path.CloseFigure();
                }
                Region = new Region(path);
            }
        }

        private void OnHudMouseMove(object sender, MouseEventArgs e)
        {
            if (!_isRecording && !_isReviewMode && _settings.HudStyle == HudStyle.TopEdgeStage && _settings.TopEdgePeekEnabled && !_isPeekExpanded)
            {
                _isPeekExpanded = true;
                RepositionAndResize();
                Invalidate();
            }
        }

        private void OnHudMouseClick(object sender, MouseEventArgs e)
        {
            if (_isRecording)
            {
                if (_doneBtnRect.Contains(e.Location)) OnFinishRequested?.Invoke();
                else if (_cancelBtnRect.Contains(e.Location)) OnCancelRequested?.Invoke();
            }
            else if (_isPeekExpanded)
            {
                if (_peekCopyRect.Contains(e.Location))
                {
                    try { Clipboard.SetText(_lastDictationText); } catch { }
                    _isPeekExpanded = false;
                    RepositionAndResize();
                }
                else if (_peekPasteRect.Contains(e.Location))
                {
                    _isPeekExpanded = false;
                    RepositionAndResize();
                    OnPeekPasteRequested?.Invoke(_lastDictationText);
                }
            }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            var g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.ClearTypeGridFit;

            using (var bg = new SolidBrush(Color.FromArgb(14, 14, 18)))
            using (var border = new Pen(Color.FromArgb(55, 244, 93, 144), 1.5f))
            {
                g.FillRectangle(bg, 0, 0, Width, Height);
                g.DrawRectangle(border, 1, 1, Width - 2, Height - 2);
            }

            if (!_isRecording && !_isReviewMode)
            {
                if (_isPeekExpanded)
                {
                    using (var lblFont = WrenFonts.Sans(8.5f, FontStyle.Bold))
                    using (var txtFont = WrenFonts.Sans(9.5f, FontStyle.Regular))
                    using (var pink = new SolidBrush(Color.FromArgb(244, 93, 144)))
                    using (var white = new SolidBrush(Color.FromArgb(240, 240, 245)))
                    using (var btnBg = new SolidBrush(Color.FromArgb(36, 36, 46)))
                    {
                        g.DrawString("LAST DICTATION ON STAGE", lblFont, pink, 16, 10);
                        string preview = _lastDictationText.Length > 48 ? _lastDictationText.Substring(0, 48) + "..." : _lastDictationText;
                        g.DrawString(preview, txtFont, white, 16, 30);

                        _peekCopyRect = new Rectangle(Width - 134, 48, 56, 24);
                        _peekPasteRect = new Rectangle(Width - 70, 48, 56, 24);
                        g.FillRectangle(btnBg, _peekCopyRect);
                        g.FillRectangle(pink, _peekPasteRect);
                        g.DrawString("Copy", lblFont, white, _peekCopyRect.X + 12, _peekCopyRect.Y + 4);
                        g.DrawString("Paste", lblFont, white, _peekPasteRect.X + 11, _peekPasteRect.Y + 4);
                    }
                }
                else if (_settings.VoiceActivationArmed)
                {
                    int alpha = (int)(150 + 95 * Math.Sin(_phase * 1.4));
                    using (var dotBrush = new SolidBrush(Color.FromArgb(alpha, 244, 93, 144)))
                    using (var f = WrenFonts.Sans(7.5f, FontStyle.Bold))
                    using (var muted = new SolidBrush(Color.FromArgb(180, 180, 195)))
                    {
                        g.FillEllipse(dotBrush, 12, 6, 9, 9);
                        g.DrawString("VOICE ARMED", f, muted, 26, 4);
                    }
                }
                return;
            }

            if (_isReviewMode)
            {
                using (var titleFont = WrenFonts.Sans(9f, FontStyle.Bold))
                using (var hintFont = WrenFonts.Sans(8f, FontStyle.Regular))
                using (var pink = new SolidBrush(Color.FromArgb(244, 93, 144)))
                using (var muted = new SolidBrush(Color.FromArgb(160, 160, 175)))
                {
                    g.DrawString("REVIEW BEFORE INSERT", titleFont, pink, 18, 14);
                    g.DrawString("Enter = Insert at cursor   •   Shift+Enter = Newline   •   Esc = Discard", hintFont, muted, 18, Height - 28);
                }
                return;
            }

            using (var badgeFont = WrenFonts.Sans(8f, FontStyle.Bold))
            using (var captionFont = WrenFonts.Sans(10f, FontStyle.Regular))
            using (var pink = new SolidBrush(Color.FromArgb(244, 93, 144)))
            using (var amber = new SolidBrush(Color.FromArgb(255, 190, 118)))
            using (var white = new SolidBrush(Color.FromArgb(245, 245, 247)))
            using (var muted = new SolidBrush(Color.FromArgb(155, 155, 170)))
            using (var btnBg = new SolidBrush(Color.FromArgb(34, 34, 44)))
            {
                g.FillEllipse(pink, 16, 14, 8, 8);
                g.DrawString(_categoryBadge.ToUpperInvariant(), badgeFont, amber, 30, 11);

                _doneBtnRect = new Rectangle(Width - 68, 10, 24, 24);
                _cancelBtnRect = new Rectangle(Width - 38, 10, 24, 24);
                g.FillEllipse(btnBg, _doneBtnRect);
                g.FillEllipse(btnBg, _cancelBtnRect);
                g.DrawString("✓", badgeFont, pink, _doneBtnRect.X + 6, _doneBtnRect.Y + 4);
                g.DrawString("✕", badgeFont, muted, _cancelBtnRect.X + 6, _cancelBtnRect.Y + 4);

                int waveBaseY = Height - 18;
                int maxBarH = _settings.HudSize == StageSizeOption.Large ? 34 : 22;
                for (int i = 0; i < _spectrum.Length; i++)
                {
                    int bh = Math.Max(4, (int)(_spectrum[i] * maxBarH));
                    int bx = 16 + i * 5;
                    int by = waveBaseY - bh;
                    g.FillRectangle(i % 2 == 0 ? pink : amber, bx, by, 3, bh);
                }

                var captionRect = new Rectangle(144, 34, Width - 160, Height - 42);
                g.DrawString(_liveText, captionFont, white, captionRect);
            }
        }
    }

    public class DictionaryToastForm : Form
    {
        private string _heard = "";
        private string _corrected = "";
        private System.Windows.Forms.Timer _hideTimer;
        public event Action<string, string> OnAcceptSuggestion;

        private Label _titleLabel;
        private Label _subLabel;

        public DictionaryToastForm()
        {
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            StartPosition = FormStartPosition.Manual;
            BackColor = Color.FromArgb(20, 20, 26);
            Size = new Size(340, 88);

            _titleLabel = new Label
            {
                ForeColor = Color.FromArgb(245, 245, 247),
                Font = WrenFonts.Sans(9.5f, FontStyle.Bold),
                Bounds = new Rectangle(16, 14, 220, 22)
            };
            _subLabel = new Label
            {
                ForeColor = Color.FromArgb(160, 160, 175),
                Font = WrenFonts.Sans(8.5f, FontStyle.Regular),
                Bounds = new Rectangle(16, 38, 220, 34)
            };

            var addBtn = new Button
            {
                Text = "Add",
                Bounds = new Rectangle(246, 18, 76, 28),
                BackColor = Color.FromArgb(244, 93, 144),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(9f, FontStyle.Bold)
            };
            addBtn.FlatAppearance.BorderSize = 0;
            addBtn.Click += (s, e) =>
            {
                Hide();
                OnAcceptSuggestion?.Invoke(_heard, _corrected);
            };

            var dismissBtn = new Button
            {
                Text = "Dismiss",
                Bounds = new Rectangle(246, 50, 76, 24),
                BackColor = Color.FromArgb(34, 34, 44),
                ForeColor = Color.FromArgb(180, 180, 195),
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(8f, FontStyle.Regular)
            };
            dismissBtn.FlatAppearance.BorderSize = 0;
            dismissBtn.Click += (s, e) => Hide();

            Controls.Add(_titleLabel);
            Controls.Add(_subLabel);
            Controls.Add(addBtn);
            Controls.Add(dismissBtn);

            _hideTimer = new System.Windows.Forms.Timer { Interval = 9000 };
            _hideTimer.Tick += (s, e) => { _hideTimer.Stop(); Hide(); };
        }

        protected override bool ShowWithoutActivation => true;

        public void ShowSuggestion(string heard, string corrected)
        {
            if (InvokeRequired)
            {
                BeginInvoke(new Action(() => ShowSuggestion(heard, corrected)));
                return;
            }
            _heard = heard;
            _corrected = corrected;
            _titleLabel.Text = "Add \"" + corrected + "\" to Dictionary?";
            _subLabel.Text = "Heard \"" + heard + "\" • Click Add to remember spelling & replacement";
            var screen = Screen.PrimaryScreen.WorkingArea;
            Location = new Point(screen.Right - Width - 20, screen.Top + 20);
            if (!Visible) Show();
            _hideTimer.Stop();
            _hideTimer.Start();
        }
    }

    public class TrayFlyoutForm : Form
    {
        private AppSettings _settings;
        private List<TranscriptHistoryItem> _history;
        private bool _showNowTab = true;
        private bool _showFormatted = true;
        private Panel _bodyPanel;
        private Button _nowTabBtn;
        private Button _histTabBtn;

        public event Action OnStartDictationClicked;
        public event Action OnOpenSettingsClicked;
        public event Action OnTranscribeFileClicked;
        public event Action<string> OnPasteHistoryItem;

        public TrayFlyoutForm(AppSettings settings, List<TranscriptHistoryItem> history)
        {
            _settings = settings;
            _history = history;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            StartPosition = FormStartPosition.Manual;
            Size = new Size(370, 500);
            BackColor = Color.FromArgb(18, 18, 24);

            BuildShell();
            Deactivate += (s, e) => Hide();
        }

        public void RefreshData(AppSettings settings, List<TranscriptHistoryItem> history)
        {
            _settings = settings;
            _history = history;
            RenderBody();
        }

        public void ShowNearTray()
        {
            var wa = Screen.PrimaryScreen.WorkingArea;
            Location = new Point(wa.Right - Width - 14, wa.Bottom - Height - 10);
            RenderBody();
            Show();
            Activate();
        }

        private void BuildShell()
        {
            var header = new Panel { Dock = DockStyle.Top, Height = 92, BackColor = Color.FromArgb(24, 24, 32) };

            var title = new Label
            {
                Text = "Wren",
                Font = WrenFonts.Serif(15f, FontStyle.Bold),
                ForeColor = Color.FromArgb(244, 93, 144),
                Bounds = new Rectangle(16, 12, 80, 26)
            };

            var statusPill = new Label
            {
                Text = _settings.HoldToTalkKey + " • " + _settings.PolishLevel,
                Font = WrenFonts.Sans(8.5f, FontStyle.Bold),
                ForeColor = Color.FromArgb(255, 190, 118),
                Bounds = new Rectangle(96, 16, 180, 20)
            };

            var gearBtn = new Button
            {
                Text = "Settings",
                Bounds = new Rectangle(284, 12, 72, 26),
                BackColor = Color.FromArgb(38, 38, 48),
                ForeColor = Color.White,
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(8.5f, FontStyle.Bold)
            };
            gearBtn.FlatAppearance.BorderSize = 0;
            gearBtn.Click += (s, e) => { Hide(); OnOpenSettingsClicked?.Invoke(); };

            _nowTabBtn = new Button
            {
                Text = "Now",
                Bounds = new Rectangle(16, 48, 164, 32),
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(9f, FontStyle.Bold)
            };
            _nowTabBtn.FlatAppearance.BorderSize = 0;
            _nowTabBtn.Click += (s, e) => { _showNowTab = true; RenderBody(); };

            _histTabBtn = new Button
            {
                Text = "History (" + _history.Count + ")",
                Bounds = new Rectangle(188, 48, 166, 32),
                FlatStyle = FlatStyle.Flat,
                Font = WrenFonts.Sans(9f, FontStyle.Bold)
            };
            _histTabBtn.FlatAppearance.BorderSize = 0;
            _histTabBtn.Click += (s, e) => { _showNowTab = false; RenderBody(); };

            header.Controls.AddRange(new Control[] { title, statusPill, gearBtn, _nowTabBtn, _histTabBtn });

            _bodyPanel = new Panel { Dock = DockStyle.Fill, AutoScroll = true, Padding = new Padding(14) };

            Controls.Add(_bodyPanel);
            Controls.Add(header);
            RenderBody();
        }

        private void RenderBody()
        {
            _nowTabBtn.BackColor = _showNowTab ? Color.FromArgb(244, 93, 144) : Color.FromArgb(34, 34, 44);
            _nowTabBtn.ForeColor = Color.White;
            _histTabBtn.BackColor = !_showNowTab ? Color.FromArgb(244, 93, 144) : Color.FromArgb(34, 34, 44);
            _histTabBtn.ForeColor = Color.White;
            _histTabBtn.Text = "History (" + _history.Count + ")";

            _bodyPanel.Controls.Clear();

            if (_showNowTab)
            {
                var dictateBtn = new Button
                {
                    Text = "●  Start Live Dictation (" + _settings.HoldToTalkKey + ")",
                    Bounds = new Rectangle(14, 12, 340, 38),
                    BackColor = Color.FromArgb(244, 93, 144),
                    ForeColor = Color.White,
                    FlatStyle = FlatStyle.Flat,
                    Font = WrenFonts.Sans(9.5f, FontStyle.Bold)
                };
                dictateBtn.FlatAppearance.BorderSize = 0;
                dictateBtn.Click += (s, e) => { Hide(); OnStartDictationClicked?.Invoke(); };

                var transFileBtn = new Button
                {
                    Text = "Transcribe Audio / Video File...",
                    Bounds = new Rectangle(14, 58, 340, 32),
                    BackColor = Color.FromArgb(32, 32, 42),
                    ForeColor = Color.FromArgb(230, 230, 240),
                    FlatStyle = FlatStyle.Flat,
                    Font = WrenFonts.Sans(9f, FontStyle.Regular)
                };
                transFileBtn.FlatAppearance.BorderSize = 0;
                transFileBtn.Click += (s, e) => { Hide(); OnTranscribeFileClicked?.Invoke(); };

                _bodyPanel.Controls.Add(dictateBtn);
                _bodyPanel.Controls.Add(transFileBtn);

                var latest = _history.FirstOrDefault();
                if (latest != null)
                {
                    var card = new Panel
                    {
                        Bounds = new Rectangle(14, 102, 340, 285),
                        BackColor = Color.FromArgb(26, 26, 34)
                    };

                    var badge = new Label
                    {
                        Text = latest.TargetAppName.ToUpperInvariant() + " • " + latest.CategoryName.ToUpperInvariant(),
                        ForeColor = Color.FromArgb(255, 190, 118),
                        Font = WrenFonts.Sans(8f, FontStyle.Bold),
                        Bounds = new Rectangle(14, 12, 220, 18)
                    };

                    var toggleBtn = new Button
                    {
                        Text = _showFormatted ? "Formatted" : "As Heard",
                        Bounds = new Rectangle(242, 8, 86, 24),
                        BackColor = Color.FromArgb(42, 42, 54),
                        ForeColor = Color.White,
                        FlatStyle = FlatStyle.Flat,
                        Font = WrenFonts.Sans(8f, FontStyle.Bold)
                    };
                    toggleBtn.FlatAppearance.BorderSize = 0;
                    toggleBtn.Click += (s, e) => { _showFormatted = !_showFormatted; RenderBody(); };

                    var txtBox = new TextBox
                    {
                        Multiline = true,
                        ReadOnly = true,
                        Text = _showFormatted ? latest.FormattedText : latest.RawText,
                        Bounds = new Rectangle(14, 38, 312, 110),
                        BackColor = Color.FromArgb(18, 18, 24),
                        ForeColor = Color.FromArgb(245, 245, 247),
                        BorderStyle = BorderStyle.None,
                        Font = WrenFonts.Sans(10f, FontStyle.Regular)
                    };

                    var traceTitle = new Label
                    {
                        Text = "HOW IT WAS WRITTEN:",
                        ForeColor = Color.FromArgb(150, 150, 165),
                        Font = WrenFonts.Sans(7.5f, FontStyle.Bold),
                        Bounds = new Rectangle(14, 156, 312, 16)
                    };

                    var traceList = new Label
                    {
                        Text = latest.TraceSteps != null && latest.TraceSteps.Count > 0
                            ? "• " + string.Join("\n• ", latest.TraceSteps)
                            : "• Verbatim capture",
                        ForeColor = Color.FromArgb(200, 200, 215),
                        Font = WrenFonts.Sans(8.5f, FontStyle.Regular),
                        Bounds = new Rectangle(14, 174, 312, 62)
                    };

                    var copyBtn = new Button
                    {
                        Text = "Copy",
                        Bounds = new Rectangle(14, 242, 150, 30),
                        BackColor = Color.FromArgb(40, 40, 52),
                        ForeColor = Color.White,
                        FlatStyle = FlatStyle.Flat,
                        Font = WrenFonts.Sans(9f, FontStyle.Bold)
                    };
                    copyBtn.FlatAppearance.BorderSize = 0;
                    copyBtn.Click += (s, e) => { try { Clipboard.SetText(latest.FormattedText); } catch { } };

                    var pasteBtn = new Button
                    {
                        Text = "Paste at Cursor",
                        Bounds = new Rectangle(176, 242, 150, 30),
                        BackColor = Color.FromArgb(244, 93, 144),
                        ForeColor = Color.White,
                        FlatStyle = FlatStyle.Flat,
                        Font = WrenFonts.Sans(9f, FontStyle.Bold)
                    };
                    pasteBtn.FlatAppearance.BorderSize = 0;
                    pasteBtn.Click += (s, e) => { Hide(); OnPasteHistoryItem?.Invoke(latest.FormattedText); };

                    card.Controls.AddRange(new Control[] { badge, toggleBtn, txtBox, traceTitle, traceList, copyBtn, pasteBtn });
                    _bodyPanel.Controls.Add(card);
                }
            }
            else
            {
                int y = 10;
                foreach (var item in _history.Take(15))
                {
                    var card = new Panel
                    {
                        Bounds = new Rectangle(14, y, 326, 98),
                        BackColor = Color.FromArgb(26, 26, 34)
                    };
                    var meta = new Label
                    {
                        Text = item.TimestampUtc.ToLocalTime().ToString("g") + " • " + item.TargetAppName + " • " + item.Wpm + " WPM",
                        ForeColor = Color.FromArgb(160, 160, 175),
                        Font = WrenFonts.Sans(8f, FontStyle.Regular),
                        Bounds = new Rectangle(12, 8, 300, 16)
                    };
                    var body = new Label
                    {
                        Text = item.FormattedText,
                        ForeColor = Color.White,
                        Font = WrenFonts.Sans(9f, FontStyle.Regular),
                        Bounds = new Rectangle(12, 26, 300, 38)
                    };
                    var copyBtn = new Button
                    {
                        Text = "Copy",
                        Bounds = new Rectangle(12, 66, 75, 24),
                        BackColor = Color.FromArgb(40, 40, 52),
                        ForeColor = Color.White,
                        FlatStyle = FlatStyle.Flat,
                        Font = WrenFonts.Sans(8f, FontStyle.Bold)
                    };
                    copyBtn.FlatAppearance.BorderSize = 0;
                    string capturedText = item.FormattedText;
                    copyBtn.Click += (s, e) => { try { Clipboard.SetText(capturedText); } catch { } };

                    var pasteBtn = new Button
                    {
                        Text = "Paste",
                        Bounds = new Rectangle(94, 66, 75, 24),
                        BackColor = Color.FromArgb(244, 93, 144),
                        ForeColor = Color.White,
                        FlatStyle = FlatStyle.Flat,
                        Font = WrenFonts.Sans(8f, FontStyle.Bold)
                    };
                    pasteBtn.FlatAppearance.BorderSize = 0;
                    pasteBtn.Click += (s, e) => { Hide(); OnPasteHistoryItem?.Invoke(capturedText); };

                    if (!string.IsNullOrEmpty(item.AudioWavPath) && File.Exists(item.AudioWavPath))
                    {
                        var playBtn = new Button
                        {
                            Text = "▶ Play Audio",
                            Bounds = new Rectangle(176, 66, 96, 24),
                            BackColor = Color.FromArgb(36, 52, 48),
                            ForeColor = Color.FromArgb(52, 211, 153),
                            FlatStyle = FlatStyle.Flat,
                            Font = WrenFonts.Sans(8f, FontStyle.Bold)
                        };
                        playBtn.FlatAppearance.BorderSize = 0;
                        string wav = item.AudioWavPath;
                        playBtn.Click += (s, e) => { try { Win32Native.PlaySound(wav, IntPtr.Zero, 0x00020001); } catch { } };
                        card.Controls.Add(playBtn);
                    }

                    card.Controls.AddRange(new Control[] { meta, body, copyBtn, pasteBtn });
                    _bodyPanel.Controls.Add(card);
                    y += 108;
                }
            }
        }
    }
}
