using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;

namespace WrenWindows
{
    public class FormattingPipelineResult
    {
        public string OriginalText { get; set; } = "";
        public string CleanText { get; set; } = "";
        public string FinalText { get; set; } = "";
        public List<string> TraceSteps { get; set; } = new List<string>();
        public string MatchedSnippet { get; set; } = "";
    }

    public static class FormattingEngine
    {
        public static FormattingPipelineResult Process(
            string rawInput,
            AppSettings settings,
            AppFormattingCategory targetCategory,
            List<string> workspaceFiles,
            string selectedText = null,
            string precedingText = null,
            AppStyleRule appRule = null)
        {
            if (settings.TranslationEnabled) throw new WrenException("FEATURE_UNSUPPORTED", "Translation is unavailable in this build.");
            var res = new FormattingPipelineResult { OriginalText = rawInput ?? "" };
            if (appRule != null) targetCategory = appRule.Category;
            string text = (rawInput ?? "").Trim();
            if (string.IsNullOrEmpty(text)) return res;

            // 0. Check if user is editing selected text by voice ("turn this into bullet points", "uppercase", "lowercase")
            if (settings.VoiceTransformEnabled && !string.IsNullOrWhiteSpace(selectedText))
            {
                string transformed = TryApplyVoiceSelectionTransform(text, selectedText, res.TraceSteps);
                if (transformed != null)
                {
                    res.CleanText = transformed;
                    res.FinalText = transformed;
                    return res;
                }
            }

            // 1. Deterministic fuzzy dictionary correction (legacy settings property retained for compatibility)
            if (settings.ParakeetWordCheckEnabled && settings.DictionaryTerms != null && settings.DictionaryTerms.Count > 0)
            {
                string rescored = RescoreCustomDictionary(text, settings.DictionaryTerms.Select(t => t.Term).ToList());
                if (rescored != text)
                {
                    res.TraceSteps.Add("Dictionary spelling correction");
                    text = rescored;
                }
            }

            // 2. Voice Snippets (standalone + lead-in verb + mid-sentence splice)
            if (settings.VoiceSnippets != null && settings.VoiceSnippets.Count > 0)
            {
                bool isStandalone;
                string matchedTrig;
                string expanded = ExpandVoiceSnippets(text, settings.VoiceSnippets, out matchedTrig, out isStandalone);
                if (expanded != null)
                {
                    res.MatchedSnippet = matchedTrig;
                    res.TraceSteps.Add("Voice snippet: \"" + matchedTrig + "\"");
                    if (isStandalone)
                    {
                        res.CleanText = expanded;
                        res.FinalText = expanded;
                        return res;
                    }
                    text = expanded;
                }
            }

            // 3. Spoken Punctuation (with prose idiom protection)
            if (settings.SpokenPunctuationEnabled)
            {
                string afterPunct = ApplySpokenPunctuation(text);
                if (afterPunct != text)
                {
                    res.TraceSteps.Add("Spoken punctuation");
                    text = afterPunct;
                }
            }

            // 4. Terminal / IDE Exact Words mode or Verbatim polish
            if (targetCategory == AppFormattingCategory.ExactWords || settings.PolishLevel == PolishLevel.Verbatim)
            {
                if (settings.DeveloperModeEnabled)
                {
                    string afterDev = ApplyDeveloperMode(text, workspaceFiles ?? new List<string>());
                    if (afterDev != text)
                    {
                        res.TraceSteps.Add("Developer mode (CLI & workspace filenames)");
                        text = afterDev;
                    }
                }
                res.CleanText = text;
                res.FinalText = text;
                return res;
            }

            // 5. Dictionary Replacements ("heard" -> "written")
            if (settings.DictionaryReplacements != null)
            {
                foreach (var rep in settings.DictionaryReplacements)
                {
                    if (!rep.Enabled || string.IsNullOrWhiteSpace(rep.Heard)) continue;
                    string pat = @"\b" + Regex.Escape(rep.Heard.Trim()) + @"\b";
                    if (Regex.IsMatch(text, pat, RegexOptions.IgnoreCase))
                    {
                        text = Regex.Replace(text, pat, rep.Written ?? "", RegexOptions.IgnoreCase);
                        res.TraceSteps.Add("Replacement: " + rep.Heard + " -> " + rep.Written);
                    }
                }
            }

            // 6. Remove hesitation & discourse fillers
            string afterFillers = RemoveFillers(text);
            if (afterFillers != text)
            {
                res.TraceSteps.Add("Removed filler words");
                text = afterFillers;
            }

            // 7. Deterministic Self-Corrections ("scratch that", "no wait", "make that", "I mean", "or rather")
            string afterCorr = ApplySelfCorrections(text);
            if (afterCorr != text)
            {
                res.TraceSteps.Add("Resolved self-correction");
                text = afterCorr;
            }

            // 8. Spoken Numbers, Currencies, Percentages, Ratios, Dimensions, Times
            string afterNums = ConvertNumbersAndUnits(text);
            if (afterNums != text)
            {
                res.TraceSteps.Add("Formatted numbers & units");
                text = afterNums;
            }

            // 9. Work Initialisms & Canonical Brand Casing
            string afterBrands = ApplyInitialismsAndBrands(text, settings.DictionaryTerms);
            if (afterBrands != text)
            {
                res.TraceSteps.Add("Applied initialisms & brand casing");
                text = afterBrands;
            }

            // 10. Developer Mode file & command matching
            if (settings.DeveloperModeEnabled)
            {
                string afterDev = ApplyDeveloperMode(text, workspaceFiles ?? new List<string>());
                if (afterDev != text)
                {
                    res.TraceSteps.Add("Developer mode file/command match");
                    text = afterDev;
                }
            }

            // 11. Category & Tone formatting
            string cleanOut = FinalizeCategoryAndTone(text, appRule != null && appRule.Tone != FormattingTone.Auto ? appRule.Tone : settings.DefaultTone, targetCategory, precedingText);
            res.CleanText = cleanOut;

            if (settings.PolishLevel == PolishLevel.Polished)
            {
                string polished = ApplyPolishedRefinement(cleanOut, targetCategory, settings, res.TraceSteps);
                res.FinalText = polished;
            }
            else
            {
                res.FinalText = cleanOut;
            }

            if (appRule != null)
            {
                if (appRule.LowercaseStart && res.FinalText.Length > 0) res.FinalText = char.ToLowerInvariant(res.FinalText[0]) + res.FinalText.Substring(1);
                if (appRule.DropTrailingPeriod) res.FinalText = res.FinalText.TrimEnd('.');
            }
            return res;
        }

        private static string TryApplyVoiceSelectionTransform(string command, string selectedText, List<string> trace)
        {
            string lower = command.ToLowerInvariant();
            if (lower.Contains("bullet") || lower.Contains("list"))
            {
                trace.Add("Voice Selection Edit: Bullet list");
                var sentences = Regex.Split(selectedText.Trim(), @"(?<=[.!?])\s+").Where(s => !string.IsNullOrWhiteSpace(s));
                return string.Join("\n", sentences.Select(s => "- " + s.Trim()));
            }
            if (lower.StartsWith("uppercase") || lower.Contains("all caps"))
            {
                trace.Add("Voice Selection Edit: Uppercase");
                return selectedText.ToUpperInvariant();
            }
            if (lower.StartsWith("lowercase"))
            {
                trace.Add("Voice Selection Edit: Lowercase");
                return selectedText.ToLowerInvariant();
            }
            return null;
        }

        public static string RescoreCustomDictionary(string transcript, List<string> terms)
        {
            if (terms == null || terms.Count == 0 || string.IsNullOrWhiteSpace(transcript)) return transcript;
            string[] words = transcript.Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
            var outWords = new List<string>(words.Length);
            int i = 0;
            while (i < words.Length)
            {
                bool matchedTwo = false;
                if (i + 1 < words.Length)
                {
                    string joined = (words[i] + words[i + 1]).ToLowerInvariant();
                    foreach (var t in terms)
                    {
                        string ct = (t ?? "").Trim();
                        if (ct.Length >= 5 && Levenshtein(joined, ct.ToLowerInvariant()) <= 1)
                        {
                            outWords.Add(ct);
                            i += 2;
                            matchedTwo = true;
                            break;
                        }
                    }
                }
                if (matchedTwo) continue;

                string w = words[i];
                string stripped = w.Trim('.', ',', '!', '?', ';', ':', '"', '\'', '(', ')');
                string rep = null;
                if (stripped.Length >= 5)
                {
                    foreach (var t in terms)
                    {
                        string ct = (t ?? "").Trim();
                        if (ct.Length >= 5 && Levenshtein(stripped.ToLowerInvariant(), ct.ToLowerInvariant()) <= 2)
                        {
                            string suffix = w.Substring(stripped.Length);
                            rep = ct + suffix;
                            break;
                        }
                    }
                }
                outWords.Add(rep ?? w);
                i++;
            }
            return string.Join(" ", outWords);
        }

        public static string ExpandVoiceSnippets(string input, List<VoiceSnippet> snippets, out string matchedTrigger, out bool isStandalone)
        {
            matchedTrigger = "";
            isStandalone = false;
            string norm = input.Trim().TrimEnd('.', '!', '?', ',', ';', ':').ToLowerInvariant();
            string strippedLead = Regex.Replace(norm, @"^(?:please\s+)?(?:insert|add|paste|use|put in)\s+", "", RegexOptions.IgnoreCase);

            foreach (var snip in snippets)
            {
                if (!snip.Enabled || string.IsNullOrWhiteSpace(snip.Trigger)) continue;
                string trig = snip.Trigger.Trim().ToLowerInvariant();
                int wc = trig.Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries).Length;

                if (norm == trig || (wc >= 2 && strippedLead == trig) || (wc >= 2 && trig.Length >= 10 && Levenshtein(strippedLead, trig) <= 2))
                {
                    matchedTrigger = snip.Trigger;
                    isStandalone = true;
                    return snip.Expansion;
                }

                if (wc >= 2)
                {
                    string pat = @"\b(?:(?:insert|add|paste|use|put in)\s+)?" + Regex.Escape(trig) + @"\b";
                    if (Regex.IsMatch(input, pat, RegexOptions.IgnoreCase))
                    {
                        matchedTrigger = snip.Trigger;
                        isStandalone = false;
                        return Regex.Replace(input, pat, snip.Expansion ?? "", RegexOptions.IgnoreCase);
                    }
                }
            }
            return null;
        }

        public static string ApplySpokenPunctuation(string input)
        {
            string s = input;
            var protectedPhrases = new Dictionary<string, string>
            {
                { "colonial period", "__WREN_PROT_COL_PERIOD__" },
                { "period of time", "__WREN_PROT_PERIOD_TIME__" },
                { "time period", "__WREN_PROT_TIME_PERIOD__" },
                { "grace period", "__WREN_PROT_GRACE_PERIOD__" },
                { "trial period", "__WREN_PROT_TRIAL_PERIOD__" },
                { "colon cancer", "__WREN_PROT_COLON_CANCER__" },
                { "point of view", "__WREN_PROT_POV__" },
                { "bullet points", "__WREN_PROT_BULLET_PTS__" },
                { "bullet point", "__WREN_PROT_BULLET_PT__" }
            };

            foreach (var kv in protectedPhrases)
            {
                s = Regex.Replace(s, @"\b" + Regex.Escape(kv.Key) + @"\b", kv.Value, RegexOptions.IgnoreCase);
            }

            var rules = new Tuple<string, string>[]
            {
                Tuple.Create(@"\s*\b(?:new paragraph|next paragraph|neuer absatz|nouveau paragraphe)\b\s*", "\n\n"),
                Tuple.Create(@"\s*\b(?:new line|next line|neue zeile|nouvelle ligne)\b\s*", "\n"),
                Tuple.Create(@"\s*\b(?:ellipsis|dot dot dot|three dots)\b", "..."),
                Tuple.Create(@"\s*\b(?:exclamation mark|exclamation point|ausrufezeichen)\b", "!"),
                Tuple.Create(@"\s*\b(?:question mark|fragezeichen)\b", "?"),
                Tuple.Create(@"\s*\b(?:semicolon|semi colon|semikolon)\b", ";"),
                Tuple.Create(@"\s*\b(?:colon|doppelpunkt)\b", ":"),
                Tuple.Create(@"\s*\b(?:comma|komma|virgule)\b", ","),
                Tuple.Create(@"\s*\b(?:full stop|period|punkt)\b", ".")
            };

            foreach (var r in rules)
            {
                s = Regex.Replace(s, r.Item1, r.Item2, RegexOptions.IgnoreCase);
            }

            foreach (var kv in protectedPhrases)
            {
                s = s.Replace(kv.Value, kv.Key);
            }

            s = Regex.Replace(s, @"[ \t]+([.,!?;:])", "$1");
            return s;
        }

        public static string RemoveFillers(string input)
        {
            string s = Regex.Replace(input, @"(?:^|\s+)\b(?:um+|uh+m*|er+m*|ah+|hmm+|äh+m*|euh+)\b[,.]?\s*", " ", RegexOptions.IgnoreCase);
            s = Regex.Replace(s, @",\s*\b(?:you know|like|basically)\b,\s*", ", ", RegexOptions.IgnoreCase);
            return Regex.Replace(s.Trim(), @"[ \t]{2,}", " ");
        }

        public static string ApplySelfCorrections(string input)
        {
            string s = input;

            // 1. Number/value correction: "Bring 3 tickets, make that 4" -> "Bring 4 tickets"
            s = Regex.Replace(
                s,
                @"\b(\d+|one|two|three|four|five|six|seven|eight|nine|ten)\b([^,.;]*?),\s*(?:make that|or rather|I mean|no wait|no weight|sorry)\s+(\d+|one|two|three|four|five|six|seven|eight|nine|ten)\b",
                "$3$2",
                RegexOptions.IgnoreCase
            );

            // 2. Nearest prepositional phrase repair: "Wait for me at the lobby, scratch that, the cafe" -> "Wait for me at the cafe"
            s = Regex.Replace(
                s,
                @"\b(at|in|on|to|for|with|from|by)\s+((?:the|a|an|my|our|your|this|that)\s+[a-z0-9_-]+|[a-z0-9_-]+)\s*,?\s*(?:scratch that|no wait|no weight|wait no|actually no|never\s*mind|or rather|I mean|make that|streich das|en fait non)\s*,?\s*(?:(at|in|on|to|for|with|from|by)\s+)?([^,.;!?]+)",
                m =>
                {
                    string prep = m.Groups[3].Success && !string.IsNullOrEmpty(m.Groups[3].Value) ? m.Groups[3].Value : m.Groups[1].Value;
                    return prep + " " + m.Groups[4].Value.Trim();
                },
                RegexOptions.IgnoreCase
            );

            return s;
        }

        public static string ConvertNumbersAndUnits(string input)
        {
            string s = input;
            var tens = new Tuple<string, int>[]
            {
                Tuple.Create("twenty", 20), Tuple.Create("thirty", 30), Tuple.Create("forty", 40),
                Tuple.Create("fifty", 50), Tuple.Create("sixty", 60), Tuple.Create("seventy", 70),
                Tuple.Create("eighty", 80), Tuple.Create("ninety", 90)
            };
            var ones = new Tuple<string, int>[]
            {
                Tuple.Create("one", 1), Tuple.Create("two", 2), Tuple.Create("three", 3),
                Tuple.Create("four", 4), Tuple.Create("five", 5), Tuple.Create("six", 6),
                Tuple.Create("seven", 7), Tuple.Create("eight", 8), Tuple.Create("nine", 9)
            };

            foreach (var t in tens)
            {
                foreach (var o in ones)
                {
                    s = Regex.Replace(s, @"\b" + t.Item1 + @"[\s-]+" + o.Item1 + @"\b", (t.Item2 + o.Item2).ToString(), RegexOptions.IgnoreCase);
                }
                s = Regex.Replace(s, @"\b" + t.Item1 + @"\b", t.Item2.ToString(), RegexOptions.IgnoreCase);
            }

            // Ratios: "five over ten" -> "5/10"
            s = Regex.Replace(s, @"\b(\d+|one|two|three|four|five|six|seven|eight|nine|ten)\s+(?:over|out of)\s+(\d+|one|two|three|four|five|six|seven|eight|nine|ten)\b",
                m => WordToNum(m.Groups[1].Value) + "/" + WordToNum(m.Groups[2].Value), RegexOptions.IgnoreCase);

            // Dimensions: "20 by 30 inch" -> "20×30 inch"
            s = Regex.Replace(s, @"\b(\d+)\s+by\s+(\d+)\s+(inch|inches|ft|feet|cm|mm|m|px)\b", "$1×$2 $3", RegexOptions.IgnoreCase);

            // Percentages: "25 percent" -> "25%"
            s = Regex.Replace(s, @"\b(\d+(?:\.\d+)?)\s*percent\b", "$1%", RegexOptions.IgnoreCase);

            // Currencies
            s = Regex.Replace(s, @"\b(\d+|one|two|three|four|five|ten)\s+(thousand|million|billion|trillion)\s+dollars\b",
                m => "$" + WordToNum(m.Groups[1].Value) + " " + m.Groups[2].Value.ToLowerInvariant(), RegexOptions.IgnoreCase);
            s = Regex.Replace(s, @"\b(\d+(?:\.\d+)?)\s+dollars\b", "$$$1", RegexOptions.IgnoreCase);
            s = Regex.Replace(s, @"\b(\d+(?:\.\d+)?)\s+euros\b", "€$1", RegexOptions.IgnoreCase);

            // Times: "three thirty p m" -> "3:30 PM"
            s = Regex.Replace(s, @"\b(1[0-2]|[1-9]|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)\s+([0-5]\d)\s*(a\.?m\.?|p\.?m\.?|a\s+m|p\s+m)\b",
                m =>
                {
                    string hr = WordToNum(m.Groups[1].Value);
                    string min = m.Groups[2].Value;
                    string mer = m.Groups[3].Value.ToLowerInvariant().StartsWith("a") ? "AM" : "PM";
                    return hr + ":" + min + " " + mer;
                }, RegexOptions.IgnoreCase);

            return s;
        }

        private static string WordToNum(string w)
        {
            switch (w.ToLowerInvariant())
            {
                case "zero": return "0";
                case "one": return "1";
                case "two": return "2";
                case "three": return "3";
                case "four": return "4";
                case "five": return "5";
                case "six": return "6";
                case "seven": return "7";
                case "eight": return "8";
                case "nine": return "9";
                case "ten": return "10";
                case "eleven": return "11";
                case "twelve": return "12";
                default: return w;
            }
        }

        public static string ApplyInitialismsAndBrands(string input, List<DictionaryTerm> customTerms)
        {
            string s = input;
            var initialisms = new Tuple<string, string>[]
            {
                Tuple.Create(@"\bb\s+to\s+b\s+to\s+c\b", "B2B2C"),
                Tuple.Create(@"\bb\s+to\s+b\b", "B2B"),
                Tuple.Create(@"\bb\s+to\s+c\b", "B2C"),
                Tuple.Create(@"\bd\s+to\s+c\b", "D2C"),
                Tuple.Create(@"\bg\s+to\s+m\b", "GTM"),
                Tuple.Create(@"\ba\s*[/ ]?\s*b\s+test(s|ing)?\b", "A/B test$1"),
                Tuple.Create(@"\b(?:24\s+7|twenty[- ]four\s+seven)\b", "24/7"),
                Tuple.Create(@"\b(?:10|ten)\s+x\b", "10x"),
                Tuple.Create(@"\bone\s+on\s+one(s)?\b", "one-on-one$1"),
                Tuple.Create(@"\bq\s*(?:1|one)\b", "Q1"),
                Tuple.Create(@"\bq\s*(?:2|two)\b", "Q2"),
                Tuple.Create(@"\bq\s*(?:3|three)\b", "Q3"),
                Tuple.Create(@"\bq\s*(?:4|four)\b", "Q4"),
                Tuple.Create(@"\byear\s+over\s+year\b", "YoY"),
                Tuple.Create(@"\bu\s*i\s+u\s*x\b", "UI/UX"),
                Tuple.Create(@"\bc\s*i\s+c\s*d\b", "CI/CD"),
                Tuple.Create(@"\ba\s+p\s+i(s)?\b", "API$1"),
                Tuple.Create(@"\bs\s+d\s+k(s)?\b", "SDK$1"),
                Tuple.Create(@"\bj\s+s\s+o\s+n\b", "JSON"),
                Tuple.Create(@"\bs\s+q\s+l\b", "SQL"),
                Tuple.Create(@"\bm\s+r\s+r\b", "MRR"),
                Tuple.Create(@"\ba\s+r\s+r\b", "ARR")
            };

            foreach (var init in initialisms)
            {
                s = Regex.Replace(s, init.Item1, init.Item2, RegexOptions.IgnoreCase);
            }

            var brands = new Dictionary<string, string>
            {
                { "github", "GitHub" }, { "gitlab", "GitLab" }, { "linkedin", "LinkedIn" },
                { "youtube", "YouTube" }, { "whatsapp", "WhatsApp" }, { "chatgpt", "ChatGPT" },
                { "openai", "OpenAI" }, { "postgresql", "PostgreSQL" }, { "mysql", "MySQL" },
                { "mongodb", "MongoDB" }, { "graphql", "GraphQL" }, { "fastapi", "FastAPI" },
                { "pytorch", "PyTorch" }, { "tensorflow", "TensorFlow" }, { "typescript", "TypeScript" },
                { "javascript", "JavaScript" }, { "vs code", "VS Code" }, { "vscode", "VS Code" },
                { "cloudflare", "Cloudflare" }, { "cloudflur", "Cloudflare" },
                { "supabase", "Supabase" }, { "super base", "Supabase" },
                { "wi-fi", "Wi-Fi" }, { "wifi", "Wi-Fi" }, { "1password", "1Password" }
            };

            foreach (var kv in brands)
            {
                s = Regex.Replace(s, @"\b" + Regex.Escape(kv.Key) + @"\b", kv.Value, RegexOptions.IgnoreCase);
            }

            if (customTerms != null)
            {
                foreach (var dt in customTerms)
                {
                    if (dt != null && !string.IsNullOrWhiteSpace(dt.Term) && dt.Term.Trim().Length >= 2)
                    {
                        string t = dt.Term.Trim();
                        s = Regex.Replace(s, @"\b" + Regex.Escape(t) + @"\b", t, RegexOptions.IgnoreCase);
                    }
                }
            }

            // Sentence-initial "C " -> "See "
            s = Regex.Replace(s, @"(^|[.!?]\s+)C\s+(if|whether|what|how|why|when|where|who|you)\b", "${1}See $2");
            return s;
        }

        public static string ApplyDeveloperMode(string input, List<string> workspaceFiles)
        {
            string s = input;
            s = Regex.Replace(s, @"\bget\s+(status|commit|checkout|branch|merge|rebase|push|pull|fetch|clone|diff|log|stash|init|add)\b", "git $1", RegexOptions.IgnoreCase);
            s = Regex.Replace(s, @"\bdash\s+dash\s+([a-z0-9-]+)\b", "--$1", RegexOptions.IgnoreCase);

            // Casing commands: camel case / pascal case / snake case / kebab case
            s = Regex.Replace(s, @"\b(camel|pascal|snake|kebab)\s+case\s+([a-z0-9]+(?:\s+[a-z0-9]+){1,4})\b", m =>
            {
                string mode = m.Groups[1].Value.ToLowerInvariant();
                string[] words = m.Groups[2].Value.Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
                if (mode == "camel")
                    return words[0].ToLowerInvariant() + string.Join("", words.Skip(1).Select(Capitalize));
                if (mode == "pascal")
                    return string.Join("", words.Select(Capitalize));
                if (mode == "snake")
                    return string.Join("_", words.Select(w => w.ToLowerInvariant()));
                if (mode == "kebab")
                    return string.Join("-", words.Select(w => w.ToLowerInvariant()));
                return m.Value;
            }, RegexOptions.IgnoreCase);

            // Spoken filenames: "voice snicket store dot cs" -> "VoiceSnippetStore.cs"
            s = Regex.Replace(s, @"(?<![-\w])([a-z0-9]+(?:\s+[a-z0-9]+){0,4})\s+dot\s+(cs|rs|ts|tsx|js|jsx|py|go|cpp|c|h|json|md|yaml|yml|toml|html|css|sql)\b", m =>
            {
                string stem = m.Groups[1].Value;
                string ext = m.Groups[2].Value.ToLowerInvariant();
                string collapsed = Regex.Replace(stem, @"\s+", "").ToLowerInvariant();

                if (workspaceFiles != null)
                {
                    foreach (var wf in workspaceFiles)
                    {
                        string baseName = System.IO.Path.GetFileName(wf);
                        string wfExt = System.IO.Path.GetExtension(baseName).TrimStart('.').ToLowerInvariant();
                        string wfStem = Regex.Replace(System.IO.Path.GetFileNameWithoutExtension(baseName), @"[^a-zA-Z0-9]", "").ToLowerInvariant();
                        if (wfExt == ext && Levenshtein(collapsed, wfStem) <= 2)
                        {
                            return baseName;
                        }
                    }
                }

                string[] parts = stem.Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
                if (ext == "rs" || ext == "py")
                    return string.Join("_", parts.Select(p => p.ToLowerInvariant())) + "." + ext;
                return string.Join("", parts.Select(Capitalize)) + "." + ext;
            }, RegexOptions.IgnoreCase);

            return s;
        }

        private static string Capitalize(string w)
        {
            if (string.IsNullOrEmpty(w)) return w;
            return char.ToUpperInvariant(w[0]) + w.Substring(1).ToLowerInvariant();
        }

        private static string FinalizeCategoryAndTone(string input, FormattingTone tone, AppFormattingCategory category, string precedingText)
        {
            string s = input.Trim();
            if (string.IsNullOrEmpty(s)) return s;

            bool midSentence = !string.IsNullOrWhiteSpace(precedingText) &&
                               !precedingText.TrimEnd().EndsWith(".") &&
                               !precedingText.TrimEnd().EndsWith("!") &&
                               !precedingText.TrimEnd().EndsWith("?");

            if (tone != FormattingTone.VeryCasual && !midSentence && char.IsLower(s[0]))
            {
                s = char.ToUpperInvariant(s[0]) + s.Substring(1);
            }

            if (category == AppFormattingCategory.Search)
            {
                s = s.TrimEnd('.', '?', '!');
            }
            else if (tone == FormattingTone.VeryCasual && !s.Contains("\n"))
            {
                s = s.TrimEnd('.');
            }
            else if (tone == FormattingTone.Enthusiastic)
            {
                s = s.TrimEnd('.') + "!";
            }
            else if (!s.EndsWith(".") && !s.EndsWith("!") && !s.EndsWith("?") && !s.EndsWith(":") && !s.EndsWith("\"") && !s.EndsWith(")"))
            {
                s += ".";
            }

            return s;
        }

        private static string ApplyPolishedRefinement(string cleanText, AppFormattingCategory category, AppSettings settings, List<string> trace)
        {
            string s = cleanText;
            if (category == AppFormattingCategory.MarkdownNote)
            {
                s = Regex.Replace(s, @"(?i)^todo\s*:?\s*(.+)$", "- [ ] $1");
            }
            else if (category == AppFormattingCategory.Email)
            {
                s = Regex.Replace(s, @"^(Hi\s+[A-Za-z]+|Hello\s+[A-Za-z]+|Dear\s+[A-Za-z]+),\s*", "$1,\n\n");
            }
            trace.Add("Rule refinement (" + category + ")");
            return s;
        }

        public static int Levenshtein(string a, string b)
        {
            int m = a.Length, n = b.Length;
            int[,] dp = new int[m + 1, n + 1];
            for (int i = 0; i <= m; i++) dp[i, 0] = i;
            for (int j = 0; j <= n; j++) dp[0, j] = j;
            for (int i = 1; i <= m; i++)
            {
                for (int j = 1; j <= n; j++)
                {
                    int cost = a[i - 1] == b[j - 1] ? 0 : 1;
                    dp[i, j] = Math.Min(Math.Min(dp[i - 1, j] + 1, dp[i, j - 1] + 1), dp[i - 1, j - 1] + cost);
                }
            }
            return dp[m, n];
        }
    }
}
