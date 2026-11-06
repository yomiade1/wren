import React, { useState } from 'react';
import { formatTranscript, FormattingContext, PolishLevel, FormattingTone, AppFormattingCategory } from './formatter';

export const SETTINGS_PAGES = [
  { id: 'general', label: 'General', icon: 'settings' },
  { id: 'models', label: 'Models', icon: 'zap' },
  { id: 'formatting', label: 'Formatting', icon: 'sparkles' },
  { id: 'dictionary', label: 'Dictionary', icon: 'folder-search' },
  { id: 'snippets', label: 'Snippets', icon: 'scissors' },
  { id: 'keyboard', label: 'Keyboard & Voice', icon: 'keyboard' },
  { id: 'insertion', label: 'Insertion', icon: 'arrow-right-to-line' },
  { id: 'sound', label: 'Sound & Media', icon: 'volume-2' },
  { id: 'transcribe', label: 'Transcribe File', icon: 'file-audio' },
  { id: 'history', label: 'History', icon: 'hourglass' },
  { id: 'analytics', label: 'Analytics', icon: 'chart-column' },
  { id: 'permissions', label: 'Permissions', icon: 'lock-open' },
  { id: 'license', label: 'License & About', icon: 'key-round' },
] as const;

export function App() {
  const [activePage, setActivePage] = useState<string>('general');
  const [polishLevel, setPolishLevel] = useState<PolishLevel>('polished');
  const [tone, setTone] = useState<FormattingTone>('auto');
  const [category, setCategory] = useState<AppFormattingCategory>('standard_prose');
  const [testPhrase, setTestPhrase] = useState<string>(
    'Wait for me at the lobby, scratch that, the cafe at twenty five percent discount'
  );

  const ctx: FormattingContext = {
    polishLevel,
    category,
    tone,
    spokenPunctuationEnabled: true,
    developerModeEnabled: true,
    workspaceFiles: ['src/Services/VoiceSnippetStore.cs', 'crates/wren-formatter/src/lib.rs'],
    customDictionary: ['Wren', 'Cloudflare', 'Supabase'],
    replacements: [{ id: '1', heard: 'super base', written: 'Supabase', enabled: true }],
    snippets: [
      { id: 's1', trigger: 'my calendar link', expansion: 'https://cal.com/alex/30min', enabled: true },
    ],
  };

  const result = formatTranscript(testPhrase, ctx);

  return (
    <div className="wren-shell">
      <aside className="wren-sidebar">
        {SETTINGS_PAGES.map(page => (
          <button
            key={page.id}
            onClick={() => setActivePage(page.id)}
            className={activePage === page.id ? 'active' : ''}
          >
            {page.label}
          </button>
        ))}
      </aside>
      <main className="wren-main">
        <h1>Wren 1.7.5</h1>
        <input value={testPhrase} onChange={e => setTestPhrase(e.target.value)} />
        <pre>{result.finalText}</pre>
      </main>
    </div>
  );
}
