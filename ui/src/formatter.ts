// Wren 1.7.5 Multi-Stage Transcript Formatting Engine (TypeScript / React UI & Test Suite)

export type PolishLevel = 'verbatim' | 'clean' | 'polished';
export type AppFormattingCategory =
  | 'exact_words'
  | 'ai_prompt'
  | 'chat_message'
  | 'email'
  | 'markdown_note'
  | 'issue'
  | 'public_post'
  | 'search'
  | 'standard_prose';

export type FormattingTone =
  | 'auto'
  | 'very_casual'
  | 'casual'
  | 'neutral'
  | 'professional'
  | 'enthusiastic';

export interface VoiceSnippet {
  id: string;
  trigger: string;
  expansion: string;
  enabled: boolean;
}

export interface DictionaryReplacement {
  id: string;
  heard: string;
  written: string;
  enabled: boolean;
}

export interface FormattingContext {
  polishLevel: PolishLevel;
  category: AppFormattingCategory;
  tone: FormattingTone;
  spokenPunctuationEnabled: boolean;
  developerModeEnabled: boolean;
  workspaceFiles: string[];
  customDictionary: string[];
  replacements: DictionaryReplacement[];
  snippets: VoiceSnippet[];
}

export function levenshtein(a: string, b: string): number {
  const m = a.length;
  const n = b.length;
  const dp: number[][] = Array.from({ length: m + 1 }, () => Array(n + 1).fill(0));
  for (let i = 0; i <= m; i++) dp[i][0] = i;
  for (let j = 0; j <= n; j++) dp[0][j] = j;
  for (let i = 1; i <= m; i++) {
    for (let j = 1; j <= n; j++) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      dp[i][j] = Math.min(dp[i - 1][j] + 1, dp[i][j - 1] + 1, dp[i - 1][j - 1] + cost);
    }
  }
  return dp[m][n];
}

export function formatTranscript(raw: string, ctx: FormattingContext): {
  originalText: string;
  cleanText: string;
  finalText: string;
  traceSteps: string[];
} {
  const traceSteps: string[] = [];
  let text = raw.trim();
  if (!text) {
    return { originalText: raw, cleanText: '', finalText: '', traceSteps };
  }

  // 1. Voice Snippets (standalone + lead-in verb + mid-sentence splice)
  const norm = text.replace(/[.!?,;:]+$/, '').toLowerCase();
  const strippedLead = norm.replace(/^(?:please\s+)?(?:insert|add|paste|use|put in)\s+/i, '');
  for (const snip of ctx.snippets) {
    if (!snip.enabled || !snip.trigger.trim()) continue;
    const trig = snip.trigger.trim().toLowerCase();
    const wc = trig.split(/\s+/).length;
    if (norm === trig || (wc >= 2 && strippedLead === trig) || (wc >= 2 && trig.length >= 10 && levenshtein(strippedLead, trig) <= 2)) {
      traceSteps.push(`Voice snippet: "${snip.trigger}"`);
      return { originalText: raw, cleanText: snip.expansion, finalText: snip.expansion, traceSteps };
    }
    if (wc >= 2) {
      const escaped = trig.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const re = new RegExp(`\\b(?:(?:insert|add|paste|use|put in)\\s+)?${escaped}\\b`, 'gi');
      if (re.test(text)) {
        text = text.replace(re, snip.expansion);
        traceSteps.push(`Mid-sentence snippet: "${snip.trigger}"`);
      }
    }
  }

  // 2. Spoken Punctuation (with prose idiom protection)
  if (ctx.spokenPunctuationEnabled) {
    const before = text;
    const protectedIdioms: Array<[RegExp, string, string]> = [
      [/\bcolonial period\b/gi, '__PROT_COL_PERIOD__', 'colonial period'],
      [/\bperiod of time\b/gi, '__PROT_PERIOD_TIME__', 'period of time'],
      [/\bcolon cancer\b/gi, '__PROT_COLON_CANCER__', 'colon cancer'],
      [/\bbullet points?\b/gi, '__PROT_BULLET_PT__', 'bullet points'],
    ];
    for (const [re, tok] of protectedIdioms) text = text.replace(re, tok);
    text = text
      .replace(/\s*\b(?:new paragraph|next paragraph)\b\s*/gi, '\n\n')
      .replace(/\s*\b(?:new line|next line)\b\s*/gi, '\n')
      .replace(/\s*\b(?:ellipsis|dot dot dot)\b/gi, '...')
      .replace(/\s*\b(?:exclamation mark|exclamation point)\b/gi, '!')
      .replace(/\s*\bquestion mark\b/gi, '?')
      .replace(/\s*\b(?:semicolon|semi colon)\b/gi, ';')
      .replace(/\s*\bcolon\b/gi, ':')
      .replace(/\s*\bcomma\b/gi, ',')
      .replace(/\s*\b(?:full stop|period)\b/gi, '.');
    for (const [, tok, orig] of protectedIdioms) text = text.split(tok).join(orig);
    text = text.replace(/[ \t]+([.,!?;:])/g, '$1');
    if (text !== before) traceSteps.push('Spoken punctuation');
  }

  // 3. Exact words in Terminals / IDEs
  if (ctx.category === 'exact_words' || ctx.polishLevel === 'verbatim') {
    if (ctx.developerModeEnabled) {
      const afterDev = applyDeveloperMode(text, ctx.workspaceFiles);
      if (afterDev !== text) {
        traceSteps.push('Developer mode');
        text = afterDev;
      }
    }
    return { originalText: raw, cleanText: text, finalText: text, traceSteps };
  }

  // 4. Dictionary replacements
  for (const rep of ctx.replacements) {
    if (!rep.enabled || !rep.heard.trim()) continue;
    const esc = rep.heard.trim().replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const re = new RegExp(`\\b${esc}\\b`, 'gi');
    if (re.test(text)) {
      text = text.replace(re, rep.written);
      traceSteps.push(`Replacement: ${rep.heard} -> ${rep.written}`);
    }
  }

  // 5. Hesitation fillers
  const beforeFill = text;
  text = text.replace(/(?:^|\s+)\b(?:um+|uh+m*|er+m*|ah+|hmm+|äh+m*|euh+)\b[,.]?\s*/gi, ' ').replace(/\s{2,}/g, ' ').trim();
  if (text !== beforeFill) traceSteps.push('Removed fillers');

  // 6. Deterministic self-corrections
  const beforeCorr = text;
  text = text.replace(
    /\b(\d+|one|two|three|four|five|six|seven|eight|nine|ten)\b([^,.;]*?),\s*(?:make that|or rather|I mean|no wait|no weight|sorry)\s+(\d+|one|two|three|four|five|six|seven|eight|nine|ten)\b/gi,
    '$3$2'
  );
  text = text.replace(
    /\b(at|in|on|to|for|with|from|by)\s+((?:the|a|an|my|our|your|this|that)\s+[a-z0-9_-]+|[a-z0-9_-]+),\s*(?:scratch that|no wait|no weight|wait no|actually no|never\s*mind|or rather|I mean|make that)\s*,?\s*(?:(at|in|on|to|for|with|from|by)\s+)?([^,.;!?]+)/gi,
    (_m, p1, _old, p2, rep) => `${p2 || p1} ${rep.trim()}`
  );
  if (text !== beforeCorr) traceSteps.push('Self-correction repair');

  // 7. Numbers, currencies, percentages, ratios, dimensions, initialisms & brands
  const beforeNum = text;
  text = text
    .replace(/\btwenty[\s-]five\b/gi, '25')
    .replace(/\btwenty\b/gi, '20')
    .replace(/\bthirty\b/gi, '30')
    .replace(/\bfifty\b/gi, '50')
    .replace(/\bfive\s+over\s+ten\b/gi, '5/10')
    .replace(/\b(\d+)\s+by\s+(\d+)\s+(inch|inches|ft|cm|mm|px)\b/gi, '$1×$2 $3')
    .replace(/\b(\d+(?:\.\d+)?)\s*percent\b/gi, '$1%')
    .replace(/\b(\d+|five)\s+(thousand|million|billion)\s+dollars\b/gi, (_m, n, s) => `$${n.toLowerCase() === 'five' ? '5' : n} ${s}`)
    .replace(/\b(\d+)\s+dollars\b/gi, '$$$1')
    .replace(/\bb\s+to\s+b\s+to\s+c\b/gi, 'B2B2C')
    .replace(/\bb\s+to\s+b\b/gi, 'B2B')
    .replace(/\bb\s+to\s+c\b/gi, 'B2C')
    .replace(/\ba\s*[/ ]?\s*b\s+test(s|ing)?\b/gi, 'A/B test$1')
    .replace(/\b(?:24\s+7|twenty[- ]four\s+seven)\b/gi, '24/7')
    .replace(/\b(?:10|ten)\s+x\b/gi, '10x')
    .replace(/\bq\s*(?:1|one)\b/gi, 'Q1')
    .replace(/\bq\s*(?:2|two)\b/gi, 'Q2')
    .replace(/\bq\s*(?:3|three)\b/gi, 'Q3')
    .replace(/\bq\s*(?:4|four)\b/gi, 'Q4')
    .replace(/\bu\s*i\s+u\s*x\b/gi, 'UI/UX')
    .replace(/\bc\s*i\s+c\s*d\b/gi, 'CI/CD')
    .replace(/\bgithub\b/gi, 'GitHub')
    .replace(/\bpostgresql\b/gi, 'PostgreSQL')
    .replace(/\b(?:cloudflare|cloudflur)\b/gi, 'Cloudflare')
    .replace(/\b(?:supabase|super base)\b/gi, 'Supabase')
    .replace(/\bvs\s*code\b/gi, 'VS Code')
    .replace(/\bwi-?fi\b/gi, 'Wi-Fi')
    .replace(/(^|[.!?]\s+)C\s+(if|whether|what|how|why|when|where|you)\b/g, '$1See $2');
  if (text !== beforeNum) traceSteps.push('Numbers, initialisms & brands');

  if (ctx.developerModeEnabled) {
    text = applyDeveloperMode(text, ctx.workspaceFiles);
  }

  // Finalize capitalization & terminal punctuation
  if (ctx.tone !== 'very_casual' && text.length > 0) {
    text = text[0].toUpperCase() + text.slice(1);
  }
  if (ctx.category === 'search') {
    text = text.replace(/[.?!]+$/, '');
  } else if (ctx.tone === 'very_casual' && !text.includes('\n')) {
    text = text.replace(/\.$/, '');
  } else if (ctx.tone === 'enthusiastic') {
    text = text.replace(/\.?$/, '!');
  } else if (!/[.!?":;)]$/.test(text)) {
    text += '.';
  }

  return { originalText: raw, cleanText: text, finalText: text, traceSteps };
}

export function applyDeveloperMode(input: string, workspaceFiles: string[]): string {
  let s = input
    .replace(/\bget\s+(status|commit|checkout|branch|merge|rebase|push|pull|fetch|clone|diff|log|stash)\b/gi, 'git $1')
    .replace(/\bdash\s+dash\s+([a-z0-9-]+)\b/gi, '--$1');

  s = s.replace(/(?<![-\w])([a-z0-9]+(?:\s+[a-z0-9]+){0,4})\s+dot\s+(cs|rs|ts|tsx|js|py|cpp|c|json|md)\b/gi, (_m, stem: string, ext: string) => {
    const collapsed = stem.replace(/\s+/g, '').toLowerCase();
    for (const wf of workspaceFiles) {
      const base = wf.split(/[/\\]/).pop() || wf;
      const dotIdx = base.lastIndexOf('.');
      if (dotIdx > 0) {
        const wStem = base.slice(0, dotIdx).replace(/[^a-zA-Z0-9]/g, '').toLowerCase();
        const wExt = base.slice(dotIdx + 1).toLowerCase();
        if (wExt === ext.toLowerCase() && levenshtein(collapsed, wStem) <= 2) {
          return base;
        }
      }
    }
    const words = stem.trim().split(/\s+/);
    return words.map(w => w[0].toUpperCase() + w.slice(1).toLowerCase()).join('') + '.' + ext.toLowerCase();
  });

  return s;
}
