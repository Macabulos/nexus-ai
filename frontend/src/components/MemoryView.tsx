import { useState } from 'react';
import { Icon } from '../icons';
import { api, errorText } from '../api';
import { relativeTime } from '../format';
import type { DbStats, PreferenceRecord, ToastKind } from '../types';

interface Props {
  preferences: PreferenceRecord[];
  stats: DbStats;
  onPreferences: (prefs: PreferenceRecord[]) => void;
  onStats: (stats: DbStats) => void;
  onWiped: (scope: 'memory' | 'all') => void;
  notify: (kind: ToastKind, message: string) => void;
}

export default function MemoryView({ preferences, stats, onPreferences, onStats, onWiped, notify }: Props) {
  const [key, setKey] = useState('');
  const [value, setValue] = useState('');
  const [saving, setSaving] = useState(false);
  const [exportPath, setExportPath] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  const [confirming, setConfirming] = useState<'memory' | 'all' | null>(null);
  const [wipeText, setWipeText] = useState('');
  const [wiping, setWiping] = useState(false);

  const addPreference = async () => {
    if (!key.trim() || !value.trim()) {
      notify('error', 'Enter a key and a value for the preference.');
      return;
    }
    setSaving(true);
    try {
      const list = await api.savePreference(key.trim(), value.trim());
      onPreferences(list);
      setKey('');
      setValue('');
      notify('success', 'Preference saved.');
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setSaving(false);
    }
  };

  const removePreference = async (prefKey: string) => {
    try {
      await api.deletePreference(prefKey);
      onPreferences(preferences.filter((p) => p.key !== prefKey));
      notify('success', 'Preference deleted.');
    } catch (err) {
      notify('error', errorText(err));
    }
  };

  const exportMemory = async () => {
    setExporting(true);
    try {
      const path = await api.exportMemory();
      setExportPath(path);
      notify('success', 'Memory exported as JSON.');
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setExporting(false);
    }
  };

  const runWipe = async () => {
    if (!confirming) return;
    setWiping(true);
    try {
      const scope = confirming;
      const next = scope === 'all' ? await api.wipeAll() : await api.wipeMemory();
      onStats(next);
      onWiped(scope);
      setConfirming(null);
      setWipeText('');
      notify('success', scope === 'all' ? 'All local NEXUS data was deleted.' : 'Conversations, preferences and task history were deleted.');
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setWiping(false);
    }
  };

  const statCards: { label: string; value: number; icon: 'chat' | 'history' | 'memory' | 'activity' | 'shield' }[] = [
    { label: 'Conversations', value: stats.conversations, icon: 'chat' },
    { label: 'Messages', value: stats.messages, icon: 'activity' },
    { label: 'Tasks', value: stats.task_runs, icon: 'history' },
    { label: 'Preferences', value: stats.preferences, icon: 'memory' },
    { label: 'Audit entries', value: stats.audit_entries, icon: 'shield' },
  ];

  return (
    <div className="page memory-page">
      <div className="page-head">
        <div>
          <h1>Memory</h1>
          <p>Conversations, approved preferences and task summaries stored in a local SQLite database on this PC.</p>
        </div>
      </div>

      <div className="stat-grid">
        {statCards.map((s) => (
          <div className="card stat-card" key={s.label}>
            <div className="stat-icon">
              <Icon name={s.icon} size={17} />
            </div>
            <div className="stat-value">{s.value}</div>
            <div className="stat-label">{s.label}</div>
          </div>
        ))}
      </div>

      <div className="memory-grid">
        <div className="card">
          <div className="card-head">
            <div>
              <h3>Approved preferences</h3>
              <p className="card-sub">NEXUS only keeps preferences you approved. Notes saved by the agent ask for confirmation first.</p>
            </div>
            <span className="pill pill-muted">{preferences.length} saved</span>
          </div>

          <div className="pref-add">
            <input
              className="input input-key"
              placeholder="key (e.g. tone)"
              value={key}
              maxLength={40}
              onChange={(e) => setKey(e.target.value)}
              aria-label="Preference key"
            />
            <input
              className="input"
              placeholder="What should NEXUS remember? (e.g. I prefer short answers)"
              value={value}
              maxLength={500}
              onChange={(e) => setValue(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void addPreference();
              }}
              aria-label="Preference value"
            />
            <button className="btn primary" onClick={() => void addPreference()} disabled={saving}>
              <Icon name="plus" size={15} /> Add
            </button>
          </div>

          <div className="pref-list">
            {preferences.length === 0 && (
              <div className="empty-block small">
                <Icon name="memory" size={22} />
                <strong>No preferences yet</strong>
                <span>Ask NEXUS to “Remember that …” or add one above.</span>
              </div>
            )}
            {preferences.map((p) => (
              <div className="pref-row" key={p.key} data-testid="preference-row">
                <div className="pref-main">
                  <div className="pref-top">
                    <code className="pref-key">{p.key}</code>
                    <span className="pref-time">{relativeTime(p.updated_at)}</span>
                  </div>
                  <div className="pref-value">{p.value}</div>
                  {p.reason && <div className="pref-reason">{p.reason}</div>}
                </div>
                <button className="icon-btn danger" title="Delete preference" aria-label="Delete preference" onClick={() => void removePreference(p.key)}>
                  <Icon name="trash" size={15} />
                </button>
              </div>
            ))}
          </div>
        </div>

        <div className="memory-side">
          <div className="card">
            <div className="card-head">
              <div>
                <h3>Export</h3>
                <p className="card-sub">Write conversations, preferences and task history to a JSON file. API keys and settings are never exported.</p>
              </div>
            </div>
            <button className="btn secondary full" onClick={() => void exportMemory()} disabled={exporting}>
              <Icon name="external" size={15} /> {exporting ? 'Exporting…' : 'Export memory to JSON'}
            </button>
            {exportPath && (
              <div className="path-box" data-testid="export-path">
                <span className="label">Saved to</span>
                <code>{exportPath}</code>
              </div>
            )}
          </div>

          <div className="card card-danger">
            <div className="card-head">
              <div>
                <h3>Clear stored data</h3>
                <p className="card-sub">Deleting cannot be undone. You choose exactly what to remove.</p>
              </div>
            </div>
            <div className="danger-actions">
              <button className="btn secondary full" onClick={() => setConfirming('memory')} data-testid="wipe-memory">
                <Icon name="trash" size={15} /> Delete conversations, preferences and tasks
              </button>
              <button className="btn danger-outline full" onClick={() => setConfirming('all')} data-testid="wipe-all">
                <Icon name="alert" size={15} /> Delete everything (also settings and audit log)
              </button>
            </div>
            <p className="tiny-note">“Delete conversations, preferences and tasks” keeps your settings, permissions, allowlists and audit log.</p>
          </div>
        </div>
      </div>

      {confirming && (
        <div className="modal-backdrop" data-testid="wipe-modal">
          <div className="modal confirm-modal" role="dialog" aria-modal="true">
            <div className="approval-head">
              <div className="approval-icon confirm">
                <Icon name="alert" size={24} />
              </div>
              <div className="approval-heading">
                <div className="approval-kind">Confirm deletion</div>
                <h2 className="approval-title">
                  {confirming === 'all' ? 'Delete all local NEXUS data?' : 'Delete conversations, preferences and tasks?'}
                </h2>
              </div>
            </div>
            {confirming === 'all' ? (
              <>
                <p className="approval-detail">
                  This removes <strong>everything</strong>: conversations, messages, preferences, task history, permissions, allowlists, audit log and
                  the AI provider configuration (including any saved API key). Defaults are restored. This cannot be undone.
                </p>
                <label className="field">
                  <span>Type DELETE to confirm</span>
                  <input
                    className="input"
                    value={wipeText}
                    onChange={(e) => setWipeText(e.target.value)}
                    placeholder="DELETE"
                    autoComplete="off"
                    data-testid="wipe-confirm-input"
                  />
                </label>
              </>
            ) : (
              <p className="approval-detail">
                This permanently removes all conversations, messages, approved preferences and task history. Settings, permissions, allowlists and the
                audit log stay. This cannot be undone.
              </p>
            )}
            <div className="approval-actions">
              <button
                className="btn ghost"
                onClick={() => {
                  setConfirming(null);
                  setWipeText('');
                }}
                disabled={wiping}
              >
                Cancel
              </button>
              <span className="spacer" />
              <button
                className="btn danger"
                data-testid="wipe-confirm"
                disabled={wiping || (confirming === 'all' && wipeText.trim().toUpperCase() !== 'DELETE')}
                onClick={() => void runWipe()}
              >
                {wiping ? 'Deleting…' : confirming === 'all' ? 'Delete everything' : 'Delete data'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
