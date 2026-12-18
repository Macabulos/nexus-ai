import { useState } from 'react';
import { Icon } from '../icons';
import { api, errorText } from '../api';
import { formatDateTime, truncate } from '../format';
import type {
  AppAllowlistRecord,
  AuditRecord,
  DomainPolicyView,
  EmergencyView,
  PermissionView,
  ToastKind,
} from '../types';

interface Props {
  permissions: PermissionView[];
  onPermissions: (permissions: PermissionView[]) => void;
  allowlist: AppAllowlistRecord[];
  onAllowlist: (allowlist: AppAllowlistRecord[]) => void;
  domain: DomainPolicyView;
  onDomain: (domain: DomainPolicyView) => void;
  audit: AuditRecord[];
  onRefreshAudit: () => void;
  emergency: EmergencyView;
  onResume: () => void;
  allowedRoots: string[];
  notify: (kind: ToastKind, message: string) => void;
}

const MODES: { id: 'ask' | 'always' | 'denied'; label: string; hint: string }[] = [
  { id: 'ask', label: 'Ask', hint: 'Ask me each time' },
  { id: 'always', label: 'Allow', hint: 'Allow without asking' },
  { id: 'denied', label: 'Deny', hint: 'Never allow' },
];

function riskTone(risk: string): string {
  if (risk === 'high') return 'bad';
  if (risk === 'medium') return 'warn';
  return 'ok';
}

function outcomeTone(outcome: string): string {
  if (outcome === 'ok' || outcome === 'allow_once' || outcome === 'allow_always' || outcome === 'always') return 'ok';
  if (outcome === 'denied' || outcome === 'failed' || outcome === 'blocked' || outcome === 'timeout') return 'bad';
  return 'muted';
}

export default function SecurityView({
  permissions,
  onPermissions,
  allowlist,
  onAllowlist,
  domain,
  onDomain,
  audit,
  onRefreshAudit,
  emergency,
  onResume,
  allowedRoots,
  notify,
}: Props) {
  const [appInput, setAppInput] = useState('');
  const [appBusy, setAppBusy] = useState(false);
  const [domainInput, setDomainInput] = useState('');
  const [domainBusy, setDomainBusy] = useState(false);
  const [permBusy, setPermBusy] = useState<string | null>(null);

  const changePermission = async (key: string, mode: string) => {
    setPermBusy(key);
    try {
      const updated = await api.setPermission(key, mode);
      onPermissions(updated);
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setPermBusy(null);
    }
  };

  const addApp = async () => {
    const value = appInput.trim();
    if (!value) return;
    setAppBusy(true);
    try {
      const updated = await api.addAppAllowlist(value);
      onAllowlist(updated);
      setAppInput('');
      notify('success', `Added “${value}” to the app allowlist.`);
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setAppBusy(false);
    }
  };

  const removeApp = async (key: string) => {
    try {
      onAllowlist(await api.removeAppAllowlist(key));
    } catch (err) {
      notify('error', errorText(err));
    }
  };

  const toggleDomainPolicy = async () => {
    try {
      onDomain(await api.setDomainPolicy(!domain.restricted));
    } catch (err) {
      notify('error', errorText(err));
    }
  };

  const addDomain = async () => {
    const value = domainInput.trim();
    if (!value) return;
    setDomainBusy(true);
    try {
      const updated = await api.addDomain(value);
      onDomain(updated);
      setDomainInput('');
    } catch (err) {
      notify('error', errorText(err));
    } finally {
      setDomainBusy(false);
    }
  };

  const removeDomain = async (name: string) => {
    try {
      onDomain(await api.removeDomain(name));
    } catch (err) {
      notify('error', errorText(err));
    }
  };

  return (
    <div className="page security-page">
      <div className="page-head">
        <div>
          <h1>Security</h1>
          <p>You decide what NEXUS may do. Nothing runs without a permission, and every action is written to the audit log.</p>
        </div>
      </div>

      {emergency.active && (
        <div className="banner banner-stop" data-testid="security-emergency">
          <Icon name="alert" size={16} />
          <div className="banner-text">
            <strong>Emergency stop is active.</strong>
            <span>{emergency.reason ?? 'All agent actions are blocked.'}</span>
          </div>
          <button className="btn secondary small" onClick={onResume}>
            Resume NEXUS
          </button>
        </div>
      )}

      <div className="card">
        <div className="card-head">
          <div>
            <h3>Permissions</h3>
            <p className="card-sub">“Ask” shows a dialog before each use. “Allow” runs without asking. “Deny” blocks the capability completely.</p>
          </div>
        </div>
        <div className="perm-list">
          {permissions.map((p) => (
            <div className="perm-row" key={p.key} data-testid={`perm-${p.key}`}>
              <div className="perm-info">
                <div className="perm-title-row">
                  <span className="perm-title">{p.title}</span>
                  <code className="perm-key">{p.key}</code>
                  <span className={`pill pill-${riskTone(p.risk)}`}>{p.risk} risk</span>
                </div>
                <div className="perm-desc">{p.description}</div>
              </div>
              <div className="segmented" role="group" aria-label={`Permission ${p.key}`}>
                {MODES.map((m) => (
                  <button
                    key={m.id}
                    className={`seg ${p.mode === m.id ? `is-active is-${m.id}` : ''}`}
                    title={m.hint}
                    disabled={permBusy === p.key}
                    onClick={() => void changePermission(p.key, m.id)}
                    data-testid={`perm-${p.key}-${m.id}`}
                  >
                    {m.label}
                  </button>
                ))}
              </div>
            </div>
          ))}
        </div>
      </div>

      <div className="two-col">
        <div className="card">
          <div className="card-head">
            <div>
              <h3>App allowlist</h3>
              <p className="card-sub">NEXUS can only start apps on this list. Known apps are resolved from Windows; custom apps need a full .exe path.</p>
            </div>
            <span className="pill pill-muted">{allowlist.length} apps</span>
          </div>
          <div className="inline-form">
            <input
              className="input"
              placeholder="chrome, calculator, or C:\Apps\Tool.exe"
              value={appInput}
              onChange={(e) => setAppInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void addApp();
              }}
              aria-label="App to allow"
            />
            <button className="btn primary" onClick={() => void addApp()} disabled={appBusy || !appInput.trim()}>
              <Icon name="plus" size={15} /> Add app
            </button>
          </div>
          <div className="chip-list">
            {allowlist.map((a) => (
              <span className="allow-chip" key={a.app_key} title={a.path ?? a.app_key}>
                <span className="allow-name">{a.display_name}</span>
                <code>{a.app_key}</code>
                <button className="chip-x" aria-label={`Remove ${a.display_name}`} title="Remove from allowlist" onClick={() => void removeApp(a.app_key)}>
                  <Icon name="x" size={12} />
                </button>
              </span>
            ))}
            {allowlist.length === 0 && <span className="muted">No apps are allowed. NEXUS cannot start any app until you add one.</span>}
          </div>
        </div>

        <div className="card">
          <div className="card-head">
            <div>
              <h3>Browser websites</h3>
              <p className="card-sub">Limit the NEXUS browser to the domains you list. Without the limit, any http or https site can be opened.</p>
            </div>
            <button
              className={`switch ${domain.restricted ? 'is-on' : ''}`}
              role="switch"
              aria-checked={domain.restricted}
              aria-label="Allow only listed websites"
              onClick={() => void toggleDomainPolicy()}
              data-testid="domain-toggle"
            >
              <span />
            </button>
          </div>
          <div className={`domain-status ${domain.restricted ? 'is-restricted' : ''}`}>
            <Icon name={domain.restricted ? 'lock' : 'eye'} size={14} />
            {domain.restricted ? 'Allowlist only: every page must match a listed domain.' : 'Open browsing: all websites are allowed.'}
          </div>
          <div className="inline-form">
            <input
              className="input"
              placeholder="github.com"
              value={domainInput}
              onChange={(e) => setDomainInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void addDomain();
              }}
              aria-label="Domain to allow"
            />
            <button className="btn secondary" onClick={() => void addDomain()} disabled={domainBusy || !domainInput.trim()}>
              <Icon name="plus" size={15} /> Add domain
            </button>
          </div>
          <div className="chip-list">
            {domain.domains.map((d) => (
              <span className="allow-chip" key={d}>
                <span className="allow-name">{d}</span>
                <button className="chip-x" aria-label={`Remove ${d}`} title="Remove domain" onClick={() => void removeDomain(d)}>
                  <Icon name="x" size={12} />
                </button>
              </span>
            ))}
            {domain.domains.length === 0 && <span className="muted">No domains listed yet.</span>}
          </div>
        </div>
      </div>

      <div className="card">
        <div className="card-head">
          <div>
            <h3>File access</h3>
            <p className="card-sub">
              NEXUS reads and writes only inside these folders. It refuses <code>..</code> paths, executable file types (exe, bat, cmd, ps1, js, vbs,
              lnk, dll …) and protected system folders. Deletes always need a fresh confirmation.
            </p>
          </div>
        </div>
        <div className="root-list">
          {allowedRoots.map((root) => (
            <div className="root-row" key={root}>
              <Icon name="folder" size={14} />
              <code>{root}</code>
            </div>
          ))}
        </div>
      </div>

      <div className="card">
        <div className="card-head">
          <div>
            <h3>Audit log</h3>
            <p className="card-sub">A local record of every action, permission change and blocked attempt. The newest entries are first.</p>
          </div>
          <button className="btn ghost small" onClick={onRefreshAudit}>
            <Icon name="refresh" size={14} /> Refresh
          </button>
        </div>
        <div className="audit-table-wrap">
          <table className="audit-table" data-testid="audit-table">
            <thead>
              <tr>
                <th>Time</th>
                <th>Actor</th>
                <th>Action</th>
                <th>Target</th>
                <th>Outcome</th>
                <th>Detail</th>
              </tr>
            </thead>
            <tbody>
              {audit.length === 0 && (
                <tr>
                  <td colSpan={6} className="muted">
                    No audit entries yet.
                  </td>
                </tr>
              )}
              {audit.slice(0, 40).map((a) => (
                <tr key={a.id}>
                  <td className="nowrap">{formatDateTime(a.ts)}</td>
                  <td>
                    <span className={`actor actor-${a.actor}`}>{a.actor}</span>
                  </td>
                  <td>
                    <code>{a.action}</code>
                  </td>
                  <td className="audit-target">{a.target ?? '—'}</td>
                  <td>
                    <span className={`pill pill-${outcomeTone(a.outcome)}`}>{a.outcome}</span>
                  </td>
                  <td className="audit-detail">{a.detail ? truncate(a.detail, 120) : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
