using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Pipes;
using System.Linq;
using System.Text;
using System.Web.Script.Serialization;

namespace WrenWindows
{
    public static class CliProgram
    {
        public static int Main(string[] args)
        {
            return RunCli(args);
        }

        public static int RunCli(string[] args)
        {
            try { return RunCore(ConfigureArguments(args)); }
            catch (Exception ex) { Console.Error.WriteLine(WrenErrors.Describe(ex)); return 1; }
        }

        public static string[] ConfigureArguments(string[] args)
        {
            var remaining = new List<string>();
            bool configured = false, literal = false;
            for (int i = 0; i < (args ?? new string[0]).Length; i++)
            {
                if (args[i] == "--") literal = true;
                if (!literal && args[i] == "--data-dir")
                {
                    if (configured || ++i >= args.Length || string.IsNullOrWhiteSpace(args[i]))
                        throw new WrenException("ARGUMENT_INVALID", "Specify --data-dir <directory> once.");
                    WrenStorage.ConfigureDataDirectory(args[i]); configured = true;
                }
                else remaining.Add(args[i]);
            }
            return remaining.ToArray();
        }

        private static int RunCore(string[] args)
        {
            if (args == null || args.Length == 0 || HasFlag(args, "--help") || HasFlag(args, "-h"))
            {
                PrintHelp();
                return 0;
            }

            if (HasFlag(args, "--version") || HasFlag(args, "-v"))
            {
                Console.WriteLine("wren 1.7.5 (Windows x64 Native Local Speech & Formatting Engine)");
                return 0;
            }

            if (HasFlag(args, "--run-self-tests"))
            {
                return RunSelfTests();
            }

            string sub = args[0].ToLowerInvariant();
            if (sub == "status" || HasFlag(args, "--status"))
            {
                string status = SendPipeCommand("status");
                Console.WriteLine("Wren Daemon Status: " + status);
                return 0;
            }

            if (sub == "start" || sub == "stop" || sub == "toggle" || sub == "cancel" || sub == "settings")
            {
                string resp = SendPipeCommand("wren://" + sub);
                Console.WriteLine("Wren IPC (" + sub + "): " + resp);
                return 0;
            }

            if (sub == "transcribe")
            {
                return RunTranscribeCommand(args);
            }

            if (File.Exists(args[0]))
            {
                var list = new List<string> { "transcribe" };
                list.AddRange(args);
                return RunTranscribeCommand(list.ToArray());
            }

            Console.Error.WriteLine("Unknown command: " + args[0]);
            PrintHelp();
            return 1;
        }

        private static string SendPipeCommand(string command)
        {
            return WrenIpc.Send(command);
        }

        private static int RunTranscribeCommand(string[] args)
        {
            var files = new List<string>();
            bool writeTxt = HasFlag(args, "--txt");
            bool writeSrt = HasFlag(args, "--srt");
            bool writeVtt = HasFlag(args, "--vtt");
            bool writeMd = HasFlag(args, "--md");
            bool writeJson = HasFlag(args, "--json");

            string language = null, model = null, mode = null;
            bool force = false, literal = false;
            var formats = new[] { "--txt", "--srt", "--vtt", "--md", "--json" };
            for (int i = 1; i < args.Length; i++)
            {
                string a = args[i];
                if (!literal && a == "--") { literal = true; continue; }
                if (!literal && a == "--force") { force = true; continue; }
                if (!literal && formats.Contains(a)) continue;
                if (!literal && (a == "--model" || a == "--language" || a == "--mode" || a == "--formatting"))
                {
                    if (++i >= args.Length || args[i].StartsWith("--")) throw new WrenException("ARGUMENT_INVALID", "Missing value for " + a);
                    if (a == "--model") model = args[i];
                    else if (a == "--language") language = args[i];
                    else mode = args[i];
                    continue;
                }
                if (!literal && a.StartsWith("-")) throw new WrenException("ARGUMENT_INVALID", "Unknown option: " + a);
                files.Add(a);
            }

            if (files.Count == 0)
            {
                Console.Error.WriteLine("Error: Please specify at least one audio or video file to transcribe.");
                return 1;
            }

            if (!writeTxt && !writeSrt && !writeVtt && !writeMd && !writeJson)
            {
                writeTxt = true;
            }

            if (model != null && model != "windows-speech-builtin") throw new WrenException("MODEL_UNSUPPORTED", "Only --model windows-speech-builtin is available.");
            PolishLevel polish = PolishLevel.Clean;
            if (mode != null && (!Enum.TryParse(mode, true, out polish) || !Enum.IsDefined(typeof(PolishLevel), polish)))
                throw new WrenException("ARGUMENT_INVALID", "--mode must be verbatim, clean, or polished (rule refinement).");
            // Validate the complete batch before opening storage or generating any output.
            var inputs = files.Select(Path.GetFullPath).ToList();
            var outputs = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var input in inputs)
            {
                if (!File.Exists(input)) throw new WrenException("FILE_NOT_FOUND", "Audio file not found: " + input);
                if (!string.Equals(Path.GetExtension(input), ".wav", StringComparison.OrdinalIgnoreCase)) throw new WrenException("FORMAT_UNSUPPORTED", "Only PCM WAV input is supported: " + input);
                string basePath = Path.Combine(Path.GetDirectoryName(input), Path.GetFileNameWithoutExtension(input));
                foreach (var ext in new[] { writeTxt ? ".wren.txt" : null, writeSrt ? ".srt" : null, writeVtt ? ".vtt" : null, writeMd ? ".md" : null, writeJson ? ".wren.json" : null }.Where(e => e != null))
                {
                    string output = basePath + ext;
                    if (!outputs.Add(output)) throw new WrenException("OUTPUT_COLLISION", "Multiple inputs produce " + output);
                    if (!force && File.Exists(output)) throw new WrenException("OUTPUT_EXISTS", "Output already exists: " + output + ". Use --force to replace it with a backup.");
                }
            }
            AppSettings settings = WrenStorage.LoadSettings();
            if (model != null) settings.ActiveVoiceModelId = model;
            if (language != null) settings.SpokenLanguage = language;
            if (mode != null) settings.PolishLevel = polish;

            foreach (string file in files)
            {
                string fullPath = Path.GetFullPath(file);
                if (!File.Exists(fullPath))
                {
                    Console.Error.WriteLine("File not found: " + fullPath);
                    return 2;
                }

                Console.WriteLine("[Wren] Transcribing: " + Path.GetFileName(fullPath));
                List<FileTranscriptPiece> pieces = AudioCaptureAndSpeechEngine.TranscribeAudioFile(fullPath, settings);
                string formatted = string.Join(Environment.NewLine, pieces.Select(p => p.FormattedText));
                string baseName = Path.Combine(Path.GetDirectoryName(fullPath) ?? ".", Path.GetFileNameWithoutExtension(fullPath));

                if (writeTxt)
                {
                    string txtPath = baseName + ".wren.txt";
                    WriteExport(txtPath, formatted + Environment.NewLine, force);
                    Console.WriteLine("  -> Wrote TXT: " + txtPath);
                }

                if (writeSrt)
                {
                    string srtPath = baseName + ".srt";
                    WriteExport(srtPath, RenderSrt(pieces), force);
                    Console.WriteLine("  -> Wrote SRT: " + srtPath);
                }

                if (writeVtt)
                {
                    string vttPath = baseName + ".vtt";
                    WriteExport(vttPath, RenderVtt(pieces), force);
                    Console.WriteLine("  -> Wrote VTT: " + vttPath);
                }

                if (writeMd)
                {
                    string mdPath = baseName + ".md";
                    WriteExport(mdPath, RenderMarkdown(Path.GetFileName(fullPath), formatted, pieces), force);
                    Console.WriteLine("  -> Wrote Markdown: " + mdPath);
                }

                if (writeJson)
                {
                    string jsonPath = baseName + ".wren.json";
                    var ser = new JavaScriptSerializer();
                    string json = ser.Serialize(new
                    {
                        file = Path.GetFileName(fullPath),
                        engine = settings.ActiveVoiceModelId,
                        formattedText = formatted,
                        pieces = pieces
                    });
                    WriteExport(jsonPath, json, force);
                    Console.WriteLine("  -> Wrote JSON: " + jsonPath);
                }

                Console.WriteLine();
                Console.WriteLine(formatted);
            }

            return 0;
        }

        public static void WriteExport(string path, string text, bool force)
        {
            if (force) { WrenStorage.AtomicWrite(path, text); return; }
            using (var stream = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None))
            using (var writer = new StreamWriter(stream, new UTF8Encoding(false))) writer.Write(text);
        }

        public static string RenderSrt(List<FileTranscriptPiece> pieces)
        {
            var sb = new StringBuilder();
            for (int i = 0; i < pieces.Count; i++)
            {
                var p = pieces[i];
                sb.AppendLine((i + 1).ToString());
                sb.AppendLine(FormatSrtTimestamp(p.StartSeconds) + " --> " + FormatSrtTimestamp(p.EndSeconds));
                sb.AppendLine(p.FormattedText);
                sb.AppendLine();
            }
            return sb.ToString();
        }

        public static string RenderVtt(List<FileTranscriptPiece> pieces)
        {
            var sb = new StringBuilder();
            sb.AppendLine("WEBVTT");
            sb.AppendLine();
            foreach (var p in pieces)
            {
                sb.AppendLine(FormatVttTimestamp(p.StartSeconds) + " --> " + FormatVttTimestamp(p.EndSeconds));
                sb.AppendLine(p.FormattedText);
                sb.AppendLine();
            }
            return sb.ToString();
        }

        public static string RenderMarkdown(string fileName, string formatted, List<FileTranscriptPiece> pieces)
        {
            var sb = new StringBuilder();
            sb.AppendLine("# Wren Transcript — `" + fileName + "`");
            sb.AppendLine();
            sb.AppendLine("## Formatted Output");
            sb.AppendLine();
            sb.AppendLine(formatted);
            sb.AppendLine();
            sb.AppendLine("## Timestamped Segments");
            sb.AppendLine();
            foreach (var p in pieces)
            {
                sb.AppendLine("- **`" + FormatVttTimestamp(p.StartSeconds) + "`**: " + p.FormattedText);
            }
            return sb.ToString();
        }

        private static string FormatSrtTimestamp(double seconds)
        {
            var ts = TimeSpan.FromSeconds(Math.Max(0, seconds));
            return string.Format("{0:00}:{1:00}:{2:00},{3:000}", (int)ts.TotalHours, ts.Minutes, ts.Seconds, ts.Milliseconds);
        }

        private static string FormatVttTimestamp(double seconds)
        {
            var ts = TimeSpan.FromSeconds(Math.Max(0, seconds));
            return string.Format("{0:00}:{1:00}:{2:00}.{3:000}", (int)ts.TotalHours, ts.Minutes, ts.Seconds, ts.Milliseconds);
        }

        private static int RunSelfTests()
        {
            Console.WriteLine("Running Wren 1.7.5 Formatting & Pipeline Self-Tests...");
            int passed = 0;
            int failed = 0;

            void Check(string name, string actual, Predicate<string> pred)
            {
                if (pred(actual))
                {
                    Console.WriteLine("  [PASS] " + name + " -> " + actual.Replace("\r\n", " | ").Replace("\n", " | "));
                    passed++;
                }
                else
                {
                    Console.WriteLine("  [FAIL] " + name + " -> Actual: " + actual);
                    failed++;
                }
            }

            var settings = AppSettings.CreateDefault();
            var ws = new List<string> { "VoiceSnippetStore.cs", "FormattingEngine.cs" };

            Check("Disfluency removal",
                FormattingEngine.Process("um I think uh we should ship this today", settings, AppFormattingCategory.StandardProse, ws).FinalText,
                s => s == "I think we should ship this today.");

            Check("Self-correction (preposition)",
                FormattingEngine.Process("Wait for me at the lobby, scratch that, the cafe", settings, AppFormattingCategory.StandardProse, ws).FinalText,
                s => s == "Wait for me at the cafe.");

            Check("Self-correction (number replacement)",
                FormattingEngine.Process("Bring 3 tickets, make that 4", settings, AppFormattingCategory.StandardProse, ws).FinalText,
                s => s == "Bring 4 tickets.");

            Check("Numbers, currencies, initialisms & percentages",
                FormattingEngine.Process("we raised five million dollars for our b to b SaaS in q one at twenty five percent growth", settings, AppFormattingCategory.StandardProse, ws).FinalText,
                s => s.Contains("$5 million") && s.Contains("B2B") && s.Contains("Q1") && s.Contains("25%"));

            Check("Developer mode CLI & filename",
                FormattingEngine.Process("get commit dash dash amend voice snippet store dot cs", settings, AppFormattingCategory.ExactWords, ws).FinalText,
                s => s.Contains("git commit --amend") && s.Contains("VoiceSnippetStore.cs"));

            Check("Spoken punctuation prose idiom protection",
                FormattingEngine.Process("During the colonial period comma people wrote letters period", settings, AppFormattingCategory.StandardProse, ws).FinalText,
                s => s == "During the colonial period, people wrote letters.");

            Console.WriteLine(string.Format("Self-Test Summary: {0} passed, {1} failed.", passed, failed));
            return failed == 0 ? 0 : 1;
        }

        private static bool HasFlag(string[] args, string flag)
        {
            foreach (var a in args)
            {
                if (string.Equals(a, flag, StringComparison.OrdinalIgnoreCase)) return true;
            }
            return false;
        }

        private static void PrintHelp()
        {
            Console.WriteLine("Wren CLI 1.7.5 — Fast Local Voice Dictation & Batch Transcription for Windows");
            Console.WriteLine();
            Console.WriteLine("USAGE:");
            Console.WriteLine("  wren transcribe <file1> [file2...] [--txt] [--srt] [--vtt] [--md] [--json] [--force]");
            Console.WriteLine("  wren start | stop | toggle | cancel | settings | status");
            Console.WriteLine("  wren --run-self-tests");
            Console.WriteLine("  wren --version");
            Console.WriteLine("  Options: --language <installed culture> --model windows-speech-builtin --mode verbatim|clean|polished");
            Console.WriteLine("  Global: --data-dir <directory>. Inputs: PCM WAV only; no video, translation, external models, or diarization.");
            Console.WriteLine("  Existing exports require --force; replacements retain a .bak copy.");
        }
    }
}
