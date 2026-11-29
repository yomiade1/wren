using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Web.Script.Serialization;

namespace WrenWindows
{
    public enum PolishLevel { Verbatim, Clean, Polished }
    public enum HudStyle { TopEdgeStage, Floating }
    public enum FloatingPosition { TopLeft, TopCenter, TopRight, BottomLeft, BottomCenter, BottomRight }
    public enum StageSizeOption { Compact, Regular, Large }
    public enum PlaybackWhileRecording { DoNothing, PauseMedia, LowerVolume, MuteAudio }
    public enum AudioAutoDeletePolicy { Never, After24Hours, After7Days, After30Days, KeepLast50 }

    public enum AppFormattingCategory
    {
        ExactWords,
        AiPrompt,
        ChatMessage,
        Email,
        MarkdownNote,
        Issue,
        PublicPost,
        Search,
        StandardProse
    }

    public enum FormattingTone
    {
        Auto,
        VeryCasual,
        Casual,
        Neutral,
        Professional,
        Enthusiastic
    }

    public static class WrenFonts
    {
        private static readonly PrivateFontCollection _pfc = new PrivateFontCollection();
        private static FontFamily _serifFamily;
        private static FontFamily _sansFamily;
        private static bool _initialized;

        private static void EnsureInitialized()
        {
            if (_initialized) return;
            _initialized = true;
            try
            {
                LoadEmbeddedFont("DMSerifDisplay-Regular.ttf");
                LoadEmbeddedFont("Geist.ttf");
                foreach (var fam in _pfc.Families)
                {
                    if (fam.Name.IndexOf("Serif", StringComparison.OrdinalIgnoreCase) >= 0)
                        _serifFamily = fam;
                    else if (fam.Name.IndexOf("Geist", StringComparison.OrdinalIgnoreCase) >= 0)
                        _sansFamily = fam;
                }
            }
            catch { }
        }

        private static void LoadEmbeddedFont(string resourceName)
        {
            var asm = Assembly.GetExecutingAssembly();
            using (var stream = asm.GetManifestResourceStream(resourceName))
            {
                if (stream == null) return;
                byte[] data = new byte[stream.Length];
                stream.Read(data, 0, data.Length);
                IntPtr ptr = Marshal.AllocCoTaskMem(data.Length);
                try
                {
                    Marshal.Copy(data, 0, ptr, data.Length);
                    _pfc.AddMemoryFont(ptr, data.Length);
                }
                finally
                {
                    Marshal.FreeCoTaskMem(ptr);
                }
            }
        }

        public static Font Serif(float size, FontStyle style = FontStyle.Regular)
        {
            EnsureInitialized();
            if (_serifFamily != null && _serifFamily.IsStyleAvailable(style))
                return new Font(_serifFamily, size, style);
            if (_serifFamily != null)
                return new Font(_serifFamily, size, FontStyle.Regular);
            return new Font("Georgia", size, style);
        }

        public static Font Sans(float size, FontStyle style = FontStyle.Regular)
        {
            EnsureInitialized();
            if (_sansFamily != null && _sansFamily.IsStyleAvailable(style))
                return new Font(_sansFamily, size, style);
            return new Font("Segoe UI", size, style);
        }
    }

    public class VoiceSnippet
    {
        public string Id { get; set; } = Guid.NewGuid().ToString("N");
        public string Trigger { get; set; } = "";
        public string Expansion { get; set; } = "";
        public bool Enabled { get; set; } = true;
    }

    public class DictionaryTerm
    {
        public string Id { get; set; } = Guid.NewGuid().ToString("N");
        public string Term { get; set; } = "";
        public string Language { get; set; } = "All";
        public int UsageCount { get; set; } = 1;
    }

    public class DictionaryReplacement
    {
        public string Id { get; set; } = Guid.NewGuid().ToString("N");
        public string Heard { get; set; } = "";
        public string Written { get; set; } = "";
        public bool Enabled { get; set; } = true;
    }

    public class AppStyleRule
    {
        public string AppProcessName { get; set; } = "";
        public string DisplayName { get; set; } = "";
        public AppFormattingCategory Category { get; set; } = AppFormattingCategory.StandardProse;
        public FormattingTone Tone { get; set; } = FormattingTone.Auto;
        public bool LowercaseStart { get; set; } = false;
        public bool DropTrailingPeriod { get; set; } = false;
    }

    public class AppSettings
    {
        // General
        public bool LaunchAtLogin { get; set; } = false;
        public HudStyle HudStyle { get; set; } = HudStyle.TopEdgeStage;
        public FloatingPosition FloatingPosition { get; set; } = FloatingPosition.TopCenter;
        public StageSizeOption HudSize { get; set; } = StageSizeOption.Regular;
        public bool TopEdgePeekEnabled { get; set; } = true;
        public bool ReviewBeforeInsert { get; set; } = false;
        public string UiLanguage { get; set; } = "en";
        public bool OnboardingCompleted { get; set; } = false;

        // Models & Language
        public string ActiveVoiceModelId { get; set; } = "windows-speech-builtin";
        public bool ParakeetWordCheckEnabled { get; set; } = true;
        public string ActiveLlmModelId { get; set; } = "";
        public string SpokenLanguage { get; set; } = "en";
        public List<string> PreferredLanguages { get; set; } = new List<string> { "en", "de", "fr", "es" };
        public bool AutoDetectLanguage { get; set; } = false;

        // Formatting
        public PolishLevel PolishLevel { get; set; } = PolishLevel.Clean;
        public FormattingTone DefaultTone { get; set; } = FormattingTone.Auto;
        public bool ContextAwarenessEnabled { get; set; } = true;
        public bool VoiceTransformEnabled { get; set; } = true;
        public bool DeveloperModeEnabled { get; set; } = true;
        public bool SpokenPunctuationEnabled { get; set; } = true;
        public bool TranslationEnabled { get; set; } = false;
        public string TranslationTargetLanguage { get; set; } = "English";
        public List<AppStyleRule> AppStyleRules { get; set; } = new List<AppStyleRule>();

        // Dictionary & Snippets
        public List<DictionaryTerm> DictionaryTerms { get; set; } = new List<DictionaryTerm>();
        public List<DictionaryReplacement> DictionaryReplacements { get; set; } = new List<DictionaryReplacement>();
        public bool LearnFromCorrections { get; set; } = true;
        public List<VoiceSnippet> VoiceSnippets { get; set; } = new List<VoiceSnippet>();

        // Keyboard, Mouse & Voice Activation
        public string HoldToTalkKey { get; set; } = "RightAlt";
        public int MouseButtonTrigger { get; set; } = 0; // 0=None, 3=Middle, 4=XButton1, 5=XButton2
        public bool HandsFreeLatchEnabled { get; set; } = true;
        public string NextLanguageShortcut { get; set; } = "Ctrl+Shift+L";
        public bool VoiceActivationArmed { get; set; } = false;
        public bool WakeWordEnabled { get; set; } = false;
        public string WakeWordPhrase { get; set; } = "Hey Wren";
        public double VadSilenceStopSeconds { get; set; } = 1.8;
        public int HandsFreeIdleTimeoutSeconds { get; set; } = 180;

        // Insertion
        public bool CopyOnlyMode { get; set; } = false;
        public bool RestoreClipboardAfterPaste { get; set; } = true;

        // Sound & Media
        public int SelectedMicrophoneIndex { get; set; } = -1; // -1 = Default
        public bool SoundCuesEnabled { get; set; } = true;
        public PlaybackWhileRecording PlaybackWhileRecording { get; set; } = PlaybackWhileRecording.LowerVolume;

        // History
        public bool SaveHistory { get; set; } = true;
        public bool SaveAudioRecordings { get; set; } = false;
        public AudioAutoDeletePolicy AudioAutoDeletePolicy { get; set; } = AudioAutoDeletePolicy.After7Days;

        // Licensing
        public string LicenseKey { get; set; } = "";
        public string LicensedEmail { get; set; } = "";
        public DateTime FirstLaunchUtc { get; set; } = DateTime.UtcNow;

        public static AppSettings CreateDefault()
        {
            var s = new AppSettings();
            s.DictionaryTerms = new List<DictionaryTerm>
            {
                new DictionaryTerm { Term = "Wren", Language = "All", UsageCount = 12 },
                new DictionaryTerm { Term = "Cloudflare", Language = "All", UsageCount = 5 },
                new DictionaryTerm { Term = "Supabase", Language = "All", UsageCount = 4 },
                new DictionaryTerm { Term = "Parakeet", Language = "en", UsageCount = 3 },
                new DictionaryTerm { Term = "Voxtral", Language = "All", UsageCount = 2 }
            };
            s.DictionaryReplacements = new List<DictionaryReplacement>
            {
                new DictionaryReplacement { Heard = "super base", Written = "Supabase", Enabled = true },
                new DictionaryReplacement { Heard = "cloud flur", Written = "Cloudflare", Enabled = true },
                new DictionaryReplacement { Heard = "rim light", Written = "Rimlight", Enabled = true }
            };
            s.VoiceSnippets = new List<VoiceSnippet>();
            s.AppStyleRules = new List<AppStyleRule>
            {
                new AppStyleRule { AppProcessName = "WindowsTerminal.exe", DisplayName = "Windows Terminal", Category = AppFormattingCategory.ExactWords, Tone = FormattingTone.Neutral },
                new AppStyleRule { AppProcessName = "Code.exe", DisplayName = "VS Code", Category = AppFormattingCategory.ExactWords, Tone = FormattingTone.Neutral },
                new AppStyleRule { AppProcessName = "Cursor.exe", DisplayName = "Cursor", Category = AppFormattingCategory.ExactWords, Tone = FormattingTone.Neutral },
                new AppStyleRule { AppProcessName = "slack.exe", DisplayName = "Slack", Category = AppFormattingCategory.ChatMessage, Tone = FormattingTone.Casual, DropTrailingPeriod = true },
                new AppStyleRule { AppProcessName = "OUTLOOK.EXE", DisplayName = "Outlook", Category = AppFormattingCategory.Email, Tone = FormattingTone.Professional }
            };
            return s;
        }
    }

    public class ModelCatalogEntry
    {
        public string Id { get; set; }
        public string Name { get; set; }
        public string Family { get; set; }
        public string HfRepo { get; set; }
        public string DownloadUrl { get; set; }
        public string Runtime { get; set; }
        public int SizeMb { get; set; }
        public int MinRamGb { get; set; }
        public bool IsStreaming { get; set; }
        public bool IsRecommended { get; set; }
        public bool IsBuiltIn { get; set; }
        public string LanguagesLabel { get; set; }
        public string Description { get; set; }
        public bool IsLlm { get; set; }
    }

    public class TranscriptHistoryItem
    {
        public string Id { get; set; } = Guid.NewGuid().ToString("N");
        public DateTime TimestampUtc { get; set; } = DateTime.UtcNow;
        public string RawText { get; set; } = "";
        public string FormattedText { get; set; } = "";
        public double DurationSeconds { get; set; } = 2.4;
        public int WordCount { get; set; } = 0;
        public int Wpm { get; set; } = 145;
        public string ModelId { get; set; } = "windows-speech-builtin";
        public string PolishLevelName { get; set; } = "Polished";
        public string TargetAppName { get; set; } = "Wren";
        public string CategoryName { get; set; } = "Standard prose";
        public List<string> TraceSteps { get; set; } = new List<string>();
        public string AudioWavPath { get; set; } = "";
    }

    public class FileTranscriptPiece
    {
        public int Index { get; set; }
        public double StartSeconds { get; set; }
        public double EndSeconds { get; set; }
        public string RawText { get; set; } = "";
        public string FormattedText { get; set; } = "";
    }

    public static class WrenStorage
    {
        private static string _dataDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Wren");
        private static readonly object StorageGate = new object();
        public static string DataDir { get { return _dataDir; } }
        public static string SettingsPath { get { return Path.Combine(DataDir, "settings.json"); } }
        public static string HistoryPath { get { return Path.Combine(DataDir, "history.json"); } }
        public static string AudioDir { get { return Path.Combine(DataDir, "AudioHistory"); } }
        public static string ModelsDir { get { return Path.Combine(DataDir, "Models"); } }

        public static void ConfigureDataDirectory(string path) { _dataDir = Path.GetFullPath(path); }

        public static void EnsureDirectories()
        {
            try { Directory.CreateDirectory(DataDir); Directory.CreateDirectory(AudioDir); }
            catch (Exception ex) { throw new WrenException("STORAGE_UNAVAILABLE", "Cannot write Wren data at " + DataDir + ". Check permissions or select --data-dir <directory>.", ex); }
        }

        private static T ReadJson<T>(string path)
        {
            try
            {
                if (new FileInfo(path).Length > 16 * 1024 * 1024) throw new IOException("JSON file exceeds the 16 MiB storage limit.");
                var value = new JavaScriptSerializer { MaxJsonLength = 16 * 1024 * 1024 }.Deserialize<T>(File.ReadAllText(path, Encoding.UTF8));
                if (value == null) throw new FormatException("The JSON root must not be null.");
                return value;
            }
            catch (Exception ex) { throw new WrenException("STORAGE_INVALID", "Cannot read " + path + ". The original file was preserved. Recover its .bak copy or move the damaged file aside. " + ex.Message, ex); }
        }

        public static void AtomicWrite(string path, string content)
        {
            string temporary = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
            try
            {
                using (var stream = new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                {
                    byte[] bytes = Encoding.UTF8.GetBytes(content);
                    stream.Write(bytes, 0, bytes.Length);
                    stream.Flush(true);
                }
                if (File.Exists(path)) File.Replace(temporary, path, path + ".bak");
                else File.Move(temporary, path);
            }
            finally { if (File.Exists(temporary)) File.Delete(temporary); }
        }

        public static AppSettings LoadSettings()
        {
            lock (StorageGate)
            {
                EnsureDirectories();
                if (!File.Exists(SettingsPath)) return AppSettings.CreateDefault();
                var settings = ReadJson<AppSettings>(SettingsPath);
                ValidateSettings(settings);
                return settings;
            }
        }

        public static void ValidateSettings(AppSettings s)
        {
            if (s.DictionaryTerms == null || s.DictionaryTerms.Any(t => t == null || t.Term == null) ||
                s.DictionaryReplacements == null || s.DictionaryReplacements.Any(t => t == null) ||
                s.VoiceSnippets == null || s.VoiceSnippets.Any(t => t == null) ||
                s.AppStyleRules == null || s.AppStyleRules.Any(t => t == null || string.IsNullOrWhiteSpace(t.AppProcessName) || !Enum.IsDefined(typeof(AppFormattingCategory), t.Category) || !Enum.IsDefined(typeof(FormattingTone), t.Tone)) || s.PreferredLanguages == null ||
                !Enum.IsDefined(typeof(PolishLevel), s.PolishLevel) || !Enum.IsDefined(typeof(HudStyle), s.HudStyle) ||
                !Enum.IsDefined(typeof(StageSizeOption), s.HudSize) || !Enum.IsDefined(typeof(FloatingPosition), s.FloatingPosition) ||
                !Enum.IsDefined(typeof(FormattingTone), s.DefaultTone) || !Enum.IsDefined(typeof(AudioAutoDeletePolicy), s.AudioAutoDeletePolicy) ||
                !Enum.IsDefined(typeof(PlaybackWhileRecording), s.PlaybackWhileRecording) ||
                double.IsNaN(s.VadSilenceStopSeconds) || s.VadSilenceStopSeconds < 0.2 || s.VadSilenceStopSeconds > 30 ||
                s.HandsFreeIdleTimeoutSeconds < 1 || s.HandsFreeIdleTimeoutSeconds > 600 || s.SelectedMicrophoneIndex < -1 ||
                string.IsNullOrWhiteSpace(s.SpokenLanguage) || string.IsNullOrWhiteSpace(s.HoldToTalkKey))
                throw new WrenException("SETTINGS_INVALID", "Settings contain invalid values. The settings file was preserved; recover its .bak copy or correct the values.");
        }

        public static void SaveSettings(AppSettings settings)
        {
            lock (StorageGate)
            {
                EnsureDirectories(); ValidateSettings(settings);
                AtomicWrite(SettingsPath, new JavaScriptSerializer().Serialize(settings));
            }
        }

        public static List<TranscriptHistoryItem> LoadHistory()
        {
            lock (StorageGate)
            {
                EnsureDirectories();
                if (!File.Exists(HistoryPath)) return new List<TranscriptHistoryItem>();
                var items = ReadJson<List<TranscriptHistoryItem>>(HistoryPath);
                if (items.Any(i => i == null)) throw new WrenException("HISTORY_INVALID", "History contains null records. The file was preserved.");
                return items;
            }
        }

        public static void SaveHistory(List<TranscriptHistoryItem> items)
        {
            lock (StorageGate)
            {
                EnsureDirectories();
                string json = new JavaScriptSerializer { MaxJsonLength = 16 * 1024 * 1024 }.Serialize(items);
                if (Encoding.UTF8.GetByteCount(json) > 16 * 1024 * 1024) throw new WrenException("HISTORY_FULL", "History reached 16 MiB. Export or clear history before saving more records.");
                AtomicWrite(HistoryPath, json);
            }
        }

        public static void ApplyAudioRetention(AudioAutoDeletePolicy policy, List<TranscriptHistoryItem> history, bool clearAll = false)
        {
            EnsureDirectories();
            // Enumerate only recordings produced by Wren, never paths supplied by history JSON.
            if ((File.GetAttributes(AudioDir) & FileAttributes.ReparsePoint) != 0)
                throw new WrenException("AUDIO_DIRECTORY_INVALID", "AudioHistory must not be a junction or symbolic link.");
            var files = new DirectoryInfo(AudioDir).GetFiles("wren-*.wav").OrderByDescending(f => f.LastWriteTimeUtc).ToArray();
            var cutoff = DateTime.UtcNow.AddDays(policy == AudioAutoDeletePolicy.After24Hours ? -1 : policy == AudioAutoDeletePolicy.After7Days ? -7 : -30);
            for (int i = 0; i < files.Length; i++)
            {
                var f = files[i];
                bool remove = clearAll || (policy == AudioAutoDeletePolicy.KeepLast50 ? i >= 50 : policy != AudioAutoDeletePolicy.Never && f.LastWriteTimeUtc < cutoff);
                if (!remove || (f.Attributes & FileAttributes.ReparsePoint) != 0) continue;
                f.Delete();
                foreach (var item in history.Where(h => string.Equals(h.AudioWavPath, f.FullName, StringComparison.OrdinalIgnoreCase))) item.AudioWavPath = "";
            }
        }

        public static void ClearHistory(List<TranscriptHistoryItem> history)
        {
            ApplyAudioRetention(AudioAutoDeletePolicy.Never, history, true);
            AtomicWrite(HistoryPath, "[]");
            if (File.Exists(HistoryPath + ".bak")) File.Delete(HistoryPath + ".bak");
            history.Clear();
        }

        public static bool IsModelDownloaded(ModelCatalogEntry m) { return m.IsBuiltIn && m.Id == "windows-speech-builtin"; }

        public static List<ModelCatalogEntry> GetVoiceModels()
        {
            return new List<ModelCatalogEntry> { new ModelCatalogEntry {
                Id = "windows-speech-builtin", Name = "Windows Speech", Family = "Microsoft",
                HfRepo = "Installed Windows Speech recognizer", Runtime = "System.Speech",
                IsBuiltIn = true, IsRecommended = true, LanguagesLabel = "Installed recognition languages",
                Description = "Local WAV and microphone recognition using Windows Speech. No external model downloads."
            } };
        }

        public static List<ModelCatalogEntry> GetLlmModels() { return new List<ModelCatalogEntry>(); }

        public static void ExportShareCardPng(string filePath, List<TranscriptHistoryItem> history, bool bluePalette)
        {
            int totalWords = history.Sum(h => h.WordCount);
            int totalDictations = history.Count;
            double totalSec = Math.Max(1.0, history.Sum(h => h.DurationSeconds));
            int avgWpm = history.Count > 0 ? (int)Math.Round(history.Average(h => h.Wpm)) : 148;
            int savedMins = Math.Max(1, (int)Math.Round((totalWords / 42.0) - (totalSec / 60.0)));

            using (var bmp = new Bitmap(960, 540))
            using (var g = Graphics.FromImage(bmp))
            {
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;

                Color c1 = bluePalette ? Color.FromArgb(14, 24, 48) : Color.FromArgb(24, 15, 30);
                Color c2 = bluePalette ? Color.FromArgb(28, 64, 128) : Color.FromArgb(72, 24, 52);
                Color accent = bluePalette ? Color.FromArgb(96, 165, 250) : Color.FromArgb(244, 93, 144);

                using (var bg = new LinearGradientBrush(new Rectangle(0, 0, 960, 540), c1, c2, 135f))
                {
                    g.FillRectangle(bg, 0, 0, 960, 540);
                }

                using (var cardBrush = new SolidBrush(Color.FromArgb(190, 18, 18, 24)))
                using (var borderPen = new Pen(Color.FromArgb(70, 255, 255, 255), 1.5f))
                {
                    g.FillRectangle(cardBrush, 48, 48, 864, 444);
                    g.DrawRectangle(borderPen, 48, 48, 864, 444);
                }

                using (var titleFont = WrenFonts.Serif(28, FontStyle.Bold))
                using (var subFont = WrenFonts.Sans(12, FontStyle.Regular))
                using (var numFont = WrenFonts.Sans(34, FontStyle.Bold))
                using (var lblFont = WrenFonts.Sans(11, FontStyle.Bold))
                using (var white = new SolidBrush(Color.FromArgb(245, 245, 247)))
                using (var muted = new SolidBrush(Color.FromArgb(165, 165, 180)))
                using (var accBrush = new SolidBrush(accent))
                {
                    g.DrawString("Wren", titleFont, accBrush, 84, 78);
                    g.DrawString("LOCAL VOICE DICTATION ANALYTICS • v1.7.5", lblFont, muted, 88, 128);

                    string[] labels = { "TOTAL WORDS", "SPEAKING PACE", "TIME SAVED", "DICTATIONS" };
                    string[] values = { totalWords.ToString("N0"), avgWpm + " WPM", savedMins + " min", totalDictations.ToString("N0") };

                    for (int i = 0; i < 4; i++)
                    {
                        int x = 88 + (i % 2) * 390;
                        int y = 185 + (i / 2) * 130;
                        using (var boxBrush = new SolidBrush(Color.FromArgb(140, 32, 32, 42)))
                        {
                            g.FillRectangle(boxBrush, x, y, 350, 105);
                        }
                        g.DrawString(labels[i], lblFont, muted, x + 20, y + 16);
                        g.DrawString(values[i], numFont, white, x + 18, y + 38);
                    }

                    g.DrawString("Local Windows Speech & Rule Formatting", subFont, muted, 88, 450);
                }

                bmp.Save(filePath, ImageFormat.Png);
            }
        }
    }
}
