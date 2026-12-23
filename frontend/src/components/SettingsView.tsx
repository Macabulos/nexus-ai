import { useEffect, useState } from 'react';
import { Icon, NexusMark } from '../icons';
import { api, errorText } from '../api';
import type {
  AppSettings,
  BrowserStatus,
  PathsView,
  ProviderView,
  ToastKind,
  VoiceView,
} from '../types';

interface Props {
  provider: ProviderView;
  onProvider: (provider: ProviderView) => void;
  appSettings: AppSettings;
  onAppSettings: (settings: AppSettings) => void;
  browser: BrowserStatus;
  onBrowser: (browser: BrowserStatus) => void;
  voice: VoiceView;
  paths: PathsView;
  tools: string[];
  ocrAvailable: boolean;
  version: string;
  notify: (kind: ToastKind, message: string) => void;
}

export default function SettingsView({
  provider,
  onProvider,
  appSettings,
  onAppSettings,
  browser,
  onBrowser,
  voice,
  paths,
  tools,
  ocrAvailable,
  version,
  notify,
}: Props) {
  // Provider form
  const [preset, setPreset] = useState(provider.preset);
  const [baseUrl, setBaseUrl] = useState(provider.base_url);
  const [model, setModel] = useState(provider.model);
  const [apiKey, setApiKey] = useState('');
  const [clearKey, setClearKey] = useState(false);
  const [jsonMode, setJsonMode] = useState(provider.json_mode);
  const [timeoutSecs, setTimeoutSecs] = useState(String(provider.timeout_secs));
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<{ ok: boolean; message: string } | null>(null);

  // Voice form
  const [voiceReplies, setVoiceReplies] = useState(appSettings.voice_replies);
  const [voiceRate, setVoiceRate] = useState(appSettings.voice_rate);
  const [savingVoice, setSavingVoice] = useState(false);
  const [testingVoice, setTestingVoice] = useState(false);

  // Read from the app: learning ends in the background, when the microphone closes.
  const [onlyMyVoice, setOnlyMyVoice] = useState(false);
  useEffect(() => {
    api
      .voiceStatus()
      .then((v) => setOnlyMyVoice(v.only_my_voice ?? false))
      .catch(() => undefined);
  }, [voice.listening]);

  const [closingBrowser, setClosingBrowser] = useState(false);

  useEffect(() => {
    setPreset(provider.preset);
    setBaseUrl(provider.base_url);
    setModel(provider.model);
    setJsonMode(provider.json_mode);
    setTimeoutSecs(String(provider.timeout_secs));
    setApiKey('');
    setClearKey(false);
    setSaveError(null);
  }, [provider]);

  useEffect(() => {
    setVoiceReplies(appSettings.voice_replies);
    setVoiceRate(appSettings.voice_rate);
  }, [appSettings]);

  const selectedPreset = provider.presets.find((p) => p.id === preset);
  const isOffline = preset === 'offline';

  const changePreset = (id: string) => {
    setPreset(id);
    const p = provider.presets.find((x) => x.id === id);
    setBaseUrl(p?.base_url ?? '');
    setModel(p?.default_model ?? '');
    setTestResult(null);
    setSaveError(null);
  };

  const saveProvider = async () => {
    setSaving(true);
    setSaveError(null);
    setTestResult(null);
    try {
      const parsedTimeout = Math.max(5, Math.min(600, Number(timeoutSecs) || provider.timeout_secs || 120));
      const saved = await api.saveProviderConfig({
        preset,
        base_url: baseUrl,
        model,
        api_key: apiKey.trim() ? apiKey.trim() : null,
        clear_key: clearKey,
        json_mode: jsonMode,
        timeout_secs: parsedTimeout,
      });
      onProvider(saved);
      setApiKey('');
      setClearKey(false);
      notify('success', saved.offline ? 'Saved. NEXUS uses the offline planner.' : `Saved. Active model: ${saved.active_name ?? saved.resolved_model}`);
    } catch (err) {
      const message = errorText(err);
      setSaveError(message);
      notify('error', message);
    } finally {
      setSaving(false);
    }
  };

  const testProvider = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const result = await api.testProvider();
      setTestResult({ ok: true, message: `${result.message} (${result.latency_ms} ms)` });
    } catch (err) {
      setTestResult({ ok: false, message: errorText(err) });
    } finally {
      setTesting(false);
    }
  };

  const saveVoice = async () => {
    setSavingVoice(true);
    try {
      const saved = await api.saveAppSettings({
        voice_replies: voiceReplies,
        voice_rate: Math.max(-10, Math.min(10, Math.round(voiceRate))),
      });
      onAppSettings(saved);
      notify('success', 'Voice settings saved.');
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setSavingVoice(false);
    }
  };

  const learnMyVoice = () => api.learnMyVoice().catch((err) => notify('error', errorText(err)));

  const forgetMyVoice = async () => {
    try {
      setOnlyMyVoice((await api.forgetMyVoice()).only_my_voice ?? false);
      notify('success', 'Your saved voice was deleted. NEXUS listens to everybody.');
    } catch (err) {
      notify('error', errorText(err));
    }
  };

  const testVoice = async () => {
    setTestingVoice(true);
    try {
      await api.testVoice();
      notify('info', 'Playing a test phrase with the Windows speech voice.');
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setTestingVoice(false);
    }
  };

  const closeBrowser = async () => {
    setClosingBrowser(true);
    try {
      const status = await api.closeBrowser();
      onBrowser(status);
      notify('success', 'NEXUS browser closed.');
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setClosingBrowser(false);
    }
  };

  const openDataFolder = async () => {
    try {
      await api.openDataFolder();
    } catch (err) {
      notify('error', errorText(err));
    }
  };

  const pathRows: { label: string; value: string }[] = [
    { label: 'App data', value: paths.data_dir },
    { label: 'Database', value: `${paths.data_dir}\\nexus.db` },
    { label: 'Workspace', value: paths.workspace },
    { label: 'Screenshots', value: paths.screenshots_dir },
    { label: 'Exports', value: paths.exports_dir },
  ];

  return (
    <div className="page settings-page">
      <div className="page-head">
        <div>
          <h1>Settings</h1>
          <p>Choose the AI engine, tune voice and manage where NEXUS keeps its local files.</p>
        </div>
      </div>

      {/* AI provider */}
      <div className="card">
        <div className="card-head">
          <div>
            <h3>AI engine</h3>
            <p className="card-sub">
              NEXUS is provider-independent. Direct commands work offline with the built-in planner. Add a local or remote OpenAI-compatible model
              for free-form requests, multi-step plans and summaries.
            </p>
          </div>
          <div className={`engine-badge ${provider.offline ? 'is-offline' : 'is-model'}`} data-testid="engine-badge">
            <span className="model-dot" />
            {provider.offline ? 'Offline planner' : provider.active_name ?? provider.resolved_model}
          </div>
        </div>

        {provider.error && <div className="inline-error">Saved provider could not load: {provider.error}. NEXUS is running in offline mode.</div>}

        <div className="form-grid">
          <label className="field">
            <span>Provider</span>
            <select className="input" value={preset} onChange={(e) => changePreset(e.target.value)} data-testid="provider-preset">
              {provider.presets.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.label}
                </option>
              ))}
            </select>
            {selectedPreset && (
              <small className="field-hint">
                <span className={`pill ${selectedPreset.local ? 'pill-ok' : 'pill-warn'}`}>{selectedPreset.local ? 'runs on this PC' : 'remote'}</span>{' '}
                {selectedPreset.description}
              </small>
            )}
          </label>

          <label className="field">
            <span>Base URL</span>
            <input
              className="input"
              value={baseUrl}
              disabled={isOffline}
              onChange={(e) => setBaseUrl(e.target.value)}
              placeholder={isOffline ? 'Not used in offline mode' : selectedPreset?.base_url || 'http://127.0.0.1:1234/v1'}
              spellCheck={false}
              data-testid="provider-base-url"
            />
            <small className="field-hint">OpenAI-compatible endpoint; “/chat/completions” is added automatically.</small>
          </label>

          <label className="field">
            <span>Model</span>
            <input
              className="input"
              value={model}
              disabled={isOffline}
              onChange={(e) => setModel(e.target.value)}
              placeholder={isOffline ? 'Not used in offline mode' : selectedPreset?.default_model || 'model name, e.g. qwen2.5:7b'}
              spellCheck={false}
              data-testid="provider-model"
            />
            <small className="field-hint">
              {isOffline
                ? 'No model is used in offline mode.'
                : `Model identifier that the server expects.${selectedPreset?.default_model ? ` Default for this preset: ${selectedPreset.default_model}.` : ''}`}
            </small>
          </label>

          <label className="field">
            <span>API key</span>
            <input
              className="input"
              type="password"
              value={apiKey}
              disabled={isOffline}
              onChange={(e) => {
                setApiKey(e.target.value);
                if (e.target.value) setClearKey(false);
              }}
              placeholder={provider.has_key ? `Saved: ${provider.api_key_masked} — type to replace` : selectedPreset?.needs_key ? 'Required for this provider' : 'Not needed for local servers'}
              autoComplete="off"
              spellCheck={false}
              data-testid="provider-api-key"
            />
            <small className="field-hint">
              Stored only in the local NEXUS database on this PC. It is never shown again and never exported.
            </small>
            {provider.has_key && (
              <label className="check">
                <input
                  type="checkbox"
                  checked={clearKey}
                  disabled={isOffline}
                  onChange={(e) => {
                    setClearKey(e.target.checked);
                    if (e.target.checked) setApiKey('');
                  }}
                />
                <span>Remove the saved key when saving</span>
              </label>
            )}
          </label>

          <label className="field">
            <span>Timeout (seconds)</span>
            <input
              className="input"
              type="number"
              min={5}
              max={600}
              value={timeoutSecs}
              disabled={isOffline}
              onChange={(e) => setTimeoutSecs(e.target.value)}
            />
            <small className="field-hint">How long one model request may take (5–600 s). Local models on slow PCs may need more.</small>
          </label>

          <label className="field">
            <span>Structured output</span>
            <label className="check">
              <input type="checkbox" checked={jsonMode} disabled={isOffline} onChange={(e) => setJsonMode(e.target.checked)} />
              <span>Ask the server for JSON mode (response_format: json_object)</span>
            </label>
            <small className="field-hint">Recommended. If the server rejects JSON mode, NEXUS retries without it automatically.</small>
          </label>
        </div>

        {saveError && <div className="inline-error" data-testid="provider-error">{saveError}</div>}
        {testResult && (
          <div className={`inline-result ${testResult.ok ? 'is-ok' : 'is-bad'}`} data-testid="provider-test-result">
            <Icon name={testResult.ok ? 'check' : 'x'} size={15} /> {testResult.message}
          </div>
        )}

        <div className="card-actions">
          <button className="btn primary" onClick={() => void saveProvider()} disabled={saving} data-testid="save-provider">
            {saving ? 'Saving…' : 'Save provider'}
          </button>
          <button className="btn secondary" onClick={() => void testProvider()} disabled={testing || provider.offline} data-testid="test-provider">
            {testing ? (
              <>
                <span className="spinner" /> Testing…
              </>
            ) : (
              <>
                <Icon name="activity" size={15} /> Test connection
              </>
            )}
          </button>
          <span className="card-actions-note">
            {provider.offline
              ? 'Offline: direct commands still work.'
              : provider.active_local
                ? 'Local model: prompts stay on this PC.'
                : 'Remote model: prompts and tool results are sent to the provider.'}
          </span>
        </div>
      </div>

      {/* Voice */}
      <div className="two-col">
        <div className="card">
          <div className="card-head">
            <div>
              <h3>Voice</h3>
              <p className="card-sub">
                Click the microphone button in the chat once, then just talk (offline Windows speech recognition). Spoken replies use the Windows speech voice and
                can be interrupted at any time.
              </p>
            </div>
          </div>

          <div className="voice-rows">
            <div className="setting-row">
              <div>
                <strong>Only my voice: {onlyMyVoice ? 'on' : 'off'}</strong>
                <span>
                  Ignores other people and the TV. In a quiet room, click the button, wait for “Listening” and read this aloud at your normal
                  speed until it says done: “Hello NEXUS, this is my voice. Please open notepad and take a screenshot. I use this computer every
                  day for work and for fun. Search the web for the weather, read the page, and tell me what you found. Then close the window and
                  wait for my next command.” Your voice is saved only on this PC.
                </span>
              </div>
              {voice.listening ? (
                <button className="btn secondary" onClick={() => api.stopListening().catch(() => undefined)}>
                  <Icon name="mic" size={15} /> Listening… stop
                </button>
              ) : (
                <button className="btn secondary" onClick={() => void learnMyVoice()} data-testid="learn-voice">
                  <Icon name="mic" size={15} /> {onlyMyVoice ? 'Teach again' : 'Teach my voice'}
                </button>
              )}
              {onlyMyVoice && !voice.listening && (
                <button className="btn ghost" onClick={() => void forgetMyVoice()}>
                  Forget
                </button>
              )}
            </div>

            <div className="setting-row">
              <div>
                <strong>Speak replies aloud</strong>
                <span>Read every NEXUS answer with the system voice.</span>
              </div>
              <button
                className={`switch ${voiceReplies ? 'is-on' : ''}`}
                role="switch"
                aria-checked={voiceReplies}
                aria-label="Speak replies aloud"
                onClick={() => setVoiceReplies((v) => !v)}
                data-testid="voice-replies-toggle"
              >
                <span />
              </button>
            </div>

            <div className="setting-row">
              <div>
                <strong>Speech rate</strong>
                <span>-10 is slow, 0 is normal, 10 is fast. Current: {voiceRate > 0 ? `+${voiceRate}` : voiceRate}</span>
              </div>
              <input
                className="range"
                type="range"
                min={-10}
                max={10}
                step={1}
                value={voiceRate}
                onChange={(e) => setVoiceRate(Number(e.target.value))}
                aria-label="Speech rate"
              />
            </div>
          </div>

          <div className="card-actions">
            <button className="btn primary" onClick={() => void saveVoice()} disabled={savingVoice}>
              {savingVoice ? 'Saving…' : 'Save voice settings'}
            </button>
            <button className="btn secondary" onClick={() => void testVoice()} disabled={testingVoice}>
              <Icon name="volume" size={15} /> {testingVoice ? 'Starting…' : 'Test voice'}
            </button>
            {voice.speaking && (
              <button className="btn ghost" onClick={() => api.stopSpeaking().catch(() => undefined)}>
                <Icon name="stop" size={12} /> Stop speaking
              </button>
            )}
          </div>
          <p className="tiny-note">
            Uses the speech engines built into Windows, so it works offline. If no microphone or voice is installed, Windows shows the reason; NEXUS
            keeps working without voice.
          </p>
        </div>

        <div className="card">
          <div className="card-head">
            <div>
              <h3>NEXUS browser</h3>
              <p className="card-sub">
                Browser tasks run in Google Chrome or Microsoft Edge with a separate NEXUS profile. NEXUS closes the browser it started when it exits.
              </p>
            </div>
          </div>
          <div className={`browser-status ${browser.active ? 'is-active' : ''}`} data-testid="browser-status">
            <span className={`live-dot ${browser.active ? 'is-live' : ''}`} />
            {browser.active ? (
              <div>
                <strong>
                  {browser.browser ?? 'Browser'} {browser.launched ? 'running' : 'attached'}
                  {browser.port ? ` · port ${browser.port}` : ''}
                </strong>
                <span>{browser.title ? `“${browser.title}” — ` : ''}{browser.url ?? 'No page loaded yet.'}</span>
              </div>
            ) : (
              <div>
                <strong>No NEXUS browser session</strong>
                <span>It starts on the first browser instruction, for example “Open example.com in the browser”.</span>
              </div>
            )}
          </div>
          <div className="card-actions">
            <button className="btn secondary" onClick={() => void closeBrowser()} disabled={!browser.active || closingBrowser}>
              <Icon name="stop" size={12} /> {closingBrowser ? 'Closing…' : 'Close NEXUS browser'}
            </button>
          </div>
        </div>
      </div>

      {/* Data and about */}
      <div className="two-col">
        <div className="card">
          <div className="card-head">
            <div>
              <h3>Data and storage</h3>
              <p className="card-sub">Everything NEXUS stores lives in one folder on this PC. No account, no cloud sync.</p>
            </div>
          </div>
          <div className="path-list">
            {pathRows.map((row) => (
              <div className="path-row" key={row.label}>
                <span className="label">{row.label}</span>
                <code>{row.value}</code>
              </div>
            ))}
          </div>
          <div className="card-actions">
            <button className="btn secondary" onClick={() => void openDataFolder()}>
              <Icon name="folder" size={15} /> Open data folder
            </button>
          </div>
        </div>

        <div className="card about-card">
          <div className="about-head">
            <NexusMark size={54} withTile />
            <div>
              <div className="about-name">NEXUS AI</div>
              <div className="about-tag">Your Personal AI Computer Assistant</div>
              <div className="about-version">Version {version} · Windows 10 / 11 · x64</div>
            </div>
          </div>
          <div className="about-facts">
            <div>
              <span className="label">Tools registered</span>
              <strong>{tools.length}</strong>
            </div>
            <div>
              <span className="label">Offline planner</span>
              <strong>Built in</strong>
            </div>
            <div>
              <span className="label">Screen OCR</span>
              <strong>{ocrAvailable ? 'Available' : 'Not available'}</strong>
            </div>
            <div>
              <span className="label">Display scaling</span>
              <strong>Per-monitor DPI aware</strong>
            </div>
          </div>
          <details className="tool-details">
            <summary>Show all {tools.length} tools</summary>
            <div className="tool-chips">
              {tools.map((t) => (
                <code key={t}>{t}</code>
              ))}
            </div>
          </details>
        </div>
      </div>
    </div>
  );
}
