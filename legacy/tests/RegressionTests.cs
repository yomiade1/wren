using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Pipes;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using WrenWindows;

public static class RegressionTests
{
    private static int passed, failed;
    private static string root;
    private static void Check(string name, Action test)
    {
        try { test(); Console.WriteLine("PASS " + name); passed++; }
        catch (Exception ex) { Console.Error.WriteLine("FAIL " + name + ": " + ex); failed++; }
    }
    private static void Assert(bool condition, string message = "Assertion failed") { if (!condition) throw new Exception(message); }
    private static void Error(string code, Action action)
    {
        try { action(); }
        catch (WrenException ex) { Assert(ex.Code == code, ex.Code + " != " + code); return; }
        throw new Exception("Expected error " + code);
    }
    private static string PathIn(string name) { return Path.Combine(root, name); }
    private static AppSettings Settings() { return AppSettings.CreateDefault(); }

    [STAThread]
    public static int Main(string[] args)
    {
        root = Path.GetFullPath(args[0]); Directory.CreateDirectory(root);
        WrenStorage.ConfigureDataDirectory(PathIn("data"));
        Check("production formatter self-tests", () => Assert(CliProgram.RunCli(new[] { "--run-self-tests" }) == 0));
        Check("fresh history contains no demonstration records", () => Assert(WrenStorage.LoadHistory().Count == 0));
        Check("fresh settings advertise only implemented engine and opt-in audio", () => {
            var s = Settings(); Assert(s.ActiveVoiceModelId == "windows-speech-builtin" && !s.SaveAudioRecordings);
            Assert(WrenStorage.GetVoiceModels().All(m => m.IsBuiltIn) && WrenStorage.GetLlmModels().Count == 0);
        });
        Check("atomic settings backup and round trip", () => {
            var s = Settings(); WrenStorage.SaveSettings(s); s.SpokenLanguage = "de"; WrenStorage.SaveSettings(s);
            Assert(WrenStorage.LoadSettings().SpokenLanguage == "de"); Assert(File.ReadAllText(WrenStorage.SettingsPath + ".bak").Contains("\"en\""));
        });
        Check("corrupt settings preserved", () => {
            File.WriteAllText(WrenStorage.SettingsPath, "{broken");
            Error("STORAGE_INVALID", () => WrenStorage.LoadSettings()); Assert(File.ReadAllText(WrenStorage.SettingsPath) == "{broken");
            WrenStorage.SaveSettings(Settings());
        });
        Check("null and invalid settings rejected", () => {
            var s = Settings(); s.DictionaryTerms = null; Error("SETTINGS_INVALID", () => WrenStorage.ValidateSettings(s));
            s = Settings(); s.HudSize = (StageSizeOption)999; Error("SETTINGS_INVALID", () => WrenStorage.ValidateSettings(s));
        });
        Check("corrupt history is not replaced by seed data", () => {
            File.WriteAllText(WrenStorage.HistoryPath, "garbled"); Error("STORAGE_INVALID", () => WrenStorage.LoadHistory());
            Assert(File.ReadAllText(WrenStorage.HistoryPath) == "garbled"); WrenStorage.SaveHistory(new List<TranscriptHistoryItem>());
        });
        Check("storage failures are actionable", () => {
            File.WriteAllText(PathIn("not-directory"), "file");
            WrenStorage.ConfigureDataDirectory(PathIn("not-directory"));
            try { Error("STORAGE_UNAVAILABLE", () => WrenStorage.LoadSettings()); }
            finally { WrenStorage.ConfigureDataDirectory(PathIn("data")); }
        });
        Check("atomic write failure preserves old content", () => {
            string p = PathIn("locked.json"); File.WriteAllText(p, "original");
            using (File.Open(p, FileMode.Open, FileAccess.Read, FileShare.Read)) {
                try { WrenStorage.AtomicWrite(p, "replacement"); throw new Exception("Expected locked-file failure"); } catch (IOException) { }
            }
            Assert(File.ReadAllText(p) == "original"); Assert(!Directory.GetFiles(root, "*.tmp").Any());
        });
        Check("retention removes expired recordings and repairs references", () => {
            string old = Path.Combine(WrenStorage.AudioDir, "wren-old.wav"), recent = Path.Combine(WrenStorage.AudioDir, "wren-recent.wav");
            File.WriteAllText(old, "old"); File.WriteAllText(recent, "recent"); File.SetLastWriteTimeUtc(old, DateTime.UtcNow.AddDays(-8));
            var history = new List<TranscriptHistoryItem> { new TranscriptHistoryItem { AudioWavPath = old } };
            WrenStorage.ApplyAudioRetention(AudioAutoDeletePolicy.After7Days, history);
            Assert(!File.Exists(old) && File.Exists(recent) && history[0].AudioWavPath == "");
        });
        Check("clear history deletes recordings and history backups, preserves unrelated files", () => {
            string foreign = Path.Combine(WrenStorage.AudioDir, "personal.wav"); File.WriteAllText(foreign, "keep");
            var h = new List<TranscriptHistoryItem> { new TranscriptHistoryItem { FormattedText = "private" } };
            WrenStorage.SaveHistory(h); WrenStorage.SaveHistory(h); WrenStorage.ClearHistory(h);
            Assert(h.Count == 0 && WrenStorage.LoadHistory().Count == 0 && !File.Exists(WrenStorage.HistoryPath + ".bak"));
            Assert(File.Exists(foreign) && !Directory.GetFiles(WrenStorage.AudioDir, "wren-*.wav").Any());
        });
        Check("keep latest 50 retention", () => {
            for (int i = 0; i < 53; i++) { string f = Path.Combine(WrenStorage.AudioDir, "wren-" + i + ".wav"); File.WriteAllText(f, "x"); File.SetLastWriteTimeUtc(f, DateTime.UtcNow.AddMinutes(-i)); }
            WrenStorage.ApplyAudioRetention(AudioAutoDeletePolicy.KeepLast50, new List<TranscriptHistoryItem>());
            Assert(Directory.GetFiles(WrenStorage.AudioDir, "wren-*.wav").Length == 50);
        });
        Check("missing input never fabricates transcript", () => Error("FILE_NOT_FOUND", () => AudioCaptureAndSpeechEngine.TranscribeAudioFile(PathIn("missing.mp3"), Settings())));
        Check("unsupported input never fabricates transcript", () => {
            string p = PathIn("invalid.mp3"); File.WriteAllText(p, "not audio");
            Error("FORMAT_UNSUPPORTED", () => AudioCaptureAndSpeechEngine.TranscribeAudioFile(p, Settings()));
        });
        Check("malformed WAV rejected before loading recognizer", () => {
            string p = PathIn("invalid.wav"); File.WriteAllText(p, "not a wave file");
            Error("AUDIO_INVALID", () => AudioCaptureAndSpeechEngine.TranscribeAudioFile(p, Settings()));
        });
        Check("capture WAV writer and parser agree", () => {
            string p = PathIn("silence.wav"); AudioCaptureAndSpeechEngine.WriteWavFile(p, new byte[3200], 16000); AudioCaptureAndSpeechEngine.ValidateWav(p);
        });
        Check("truncated WAV extent rejected", () => {
            string p = PathIn("truncated.wav"); AudioCaptureAndSpeechEngine.WriteWavFile(p, new byte[3200], 16000);
            using (var f = File.OpenWrite(p)) f.SetLength(45);
            Error("AUDIO_INVALID", () => AudioCaptureAndSpeechEngine.ValidateWav(p));
        });
        Check("external model is explicitly unsupported", () => {
            var s = Settings(); s.ActiveVoiceModelId = "parakeet-tdt-0.6b-v3";
            Error("MODEL_UNSUPPORTED", () => AudioCaptureAndSpeechEngine.CreateRecognizer(s));
        });
        Check("unsupported translation never labels unchanged text as translation", () => {
            var s = Settings(); s.TranslationEnabled = true;
            Error("FEATURE_UNSUPPORTED", () => FormattingEngine.Process("hello", s, AppFormattingCategory.StandardProse, null));
        });
        Check("unsafe insertion rejected before touching clipboard", () => Error("TARGET_UNSAFE", () => ContextAndInsertionService.InsertTextAtTarget(new TargetContextInfo(), "private", false, true)));
        Check("export refuses overwrite and explicit force preserves backup", () => {
            string p = PathIn("existing.md"); File.WriteAllText(p, "user document");
            try { CliProgram.WriteExport(p, "replacement", false); throw new Exception("Expected collision"); } catch (IOException) { }
            Assert(File.ReadAllText(p) == "user document"); CliProgram.WriteExport(p, "replacement", true);
            Assert(File.ReadAllText(p + ".bak") == "user document");
        });
        Check("CLI rejects unknown options and missing values", () => {
            Assert(CliProgram.RunCli(new[] { "transcribe", "--bogus" }) != 0);
            Assert(CliProgram.RunCli(new[] { "transcribe", "--language" }) != 0);
            Assert(CliProgram.RunCli(new[] { "transcribe", "--model", "parakeet", PathIn("silence.wav") }) != 0);
        });
        Check("CLI catches unavailable storage without unhandled exception", () => {
            Assert(CliProgram.RunCli(new[] { "transcribe", PathIn("silence.wav"), "--data-dir", PathIn("not-directory") }) != 0);
            WrenStorage.ConfigureDataDirectory(PathIn("data"));
        });
        Check("CLI preflight protects an entire batch from collisions", () => {
            File.WriteAllText(PathIn("silence.srt"), "existing subtitles");
            Assert(CliProgram.RunCli(new[] { "transcribe", PathIn("silence.wav"), "--srt" }) != 0);
            Assert(File.ReadAllText(PathIn("silence.srt")) == "existing subtitles");
        });
        Check("subtitle exporters use real segment timestamps and syntax", () => {
            var pieces = new List<FileTranscriptPiece> { new FileTranscriptPiece { StartSeconds = 12.25, EndSeconds = 13.5, FormattedText = "Hello." } };
            Assert(CliProgram.RenderSrt(pieces).Contains("00:00:12,250 --> 00:00:13,500"));
            Assert(CliProgram.RenderVtt(pieces).StartsWith("WEBVTT") && CliProgram.RenderVtt(pieces).Contains("00:00:12.250 --> 00:00:13.500"));
        });
        Check("per-app rules own category, tone and trailing-period choice", () => {
            var rule = new AppStyleRule { AppProcessName = "chat.exe", Category = AppFormattingCategory.ChatMessage, Tone = FormattingTone.VeryCasual, LowercaseStart = true, DropTrailingPeriod = true };
            var result = FormattingEngine.Process("hello team", Settings(), AppFormattingCategory.StandardProse, null, null, null, rule);
            Assert(result.FinalText == "hello team", result.FinalText);
        });
        Check("IPC rejects oversized messages", () => {
            using (var input = new MemoryStream(Enumerable.Repeat((byte)'a', WrenIpc.MaxMessageBytes).ToArray()))
                Error("IPC_LIMIT", () => WrenIpc.ReadLineAsync(input, CancellationToken.None).GetAwaiter().GetResult());
        });
        Check("IPC rejects unterminated messages", () => {
            using (var input = new MemoryStream(Encoding.UTF8.GetBytes("start")))
                Error("IPC_EOF", () => WrenIpc.ReadLineAsync(input, CancellationToken.None).GetAwaiter().GetResult());
        });
        Check("IPC read timeout closes idle client and permits next connection", () => {
            string name = "WrenRegression_" + Guid.NewGuid().ToString("N");
            using (var server = WrenIpc.CreateServer(name))
            using (var client = new NamedPipeClientStream(".", name, PipeDirection.InOut, PipeOptions.Asynchronous)) {
                var connection = server.WaitForConnectionAsync(); client.Connect(1000); connection.GetAwaiter().GetResult();
                try { WrenIpc.ReadLineAsync(server, CancellationToken.None, 150).GetAwaiter().GetResult(); throw new Exception("Expected timeout"); }
                catch (WrenException ex) { Assert(ex.Code == "IPC_TIMEOUT", ex.ToString()); }
            }
            using (var server = WrenIpc.CreateServer(name))
            using (var client = new NamedPipeClientStream(".", name, PipeDirection.InOut, PipeOptions.Asynchronous)) {
                var connection = server.WaitForConnectionAsync(); client.Connect(1000); connection.GetAwaiter().GetResult();
                WrenIpc.WriteLine(client, "status"); Assert(WrenIpc.ReadLineAsync(server, CancellationToken.None).GetAwaiter().GetResult() == "status");
            }
        });
        Check("IPC cancellation interrupts a connected read", () => {
            string name = "WrenRegression_" + Guid.NewGuid().ToString("N");
            using (var server = WrenIpc.CreateServer(name))
            using (var client = new NamedPipeClientStream(".", name, PipeDirection.InOut, PipeOptions.Asynchronous))
            using (var cancel = new CancellationTokenSource(150)) {
                var connection = server.WaitForConnectionAsync(); client.Connect(1000); connection.GetAwaiter().GetResult();
                try { WrenIpc.ReadLineAsync(server, cancel.Token).GetAwaiter().GetResult(); throw new Exception("Expected cancellation"); }
                catch (OperationCanceledException) { }
            }
        });
        Console.WriteLine(passed + " passed; " + failed + " failed.");
        return failed == 0 ? 0 : 1;
    }
}
