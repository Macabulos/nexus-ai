import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, errorText, listenBar, listenEvents } from './api';
import type {
  ActivityState,
  AgentEvent,
  AppAllowlistRecord,
  AppSettings,
  ApprovalDecision,
  ApprovalRequest,
  AuditRecord,
  Bootstrap,
  BrowserStatus,
  ConversationRecord,
  DbStats,
  DomainPolicyView,
  EmergencyView,
  MessageRecord,
  PermissionView,
  PreferenceRecord,
  ProviderView,
  ScreenshotView,
  StepView,
  TaskRunRecord,
  ToastItem,
  ToastKind,
  ViewId,
  VoiceView,
} from './types';
import { Icon, NexusMark, type IconName } from './icons';
import TitleBar from './components/TitleBar';
import BarView from './components/BarView';
import BootScreen from './components/BootScreen';
import ChatView from './components/ChatView';
import ActivityPanel from './components/ActivityPanel';
import ApprovalModal from './components/ApprovalModal';
import HistoryView from './components/HistoryView';
import MemoryView from './components/MemoryView';
import SecurityView from './components/SecurityView';
import SettingsView from './components/SettingsView';

const EMPTY_ACTIVITY: ActivityState = {
  active: false,
  taskId: null,
  goal: '',
  source: '',
  steps: [],
  notes: [],
  status: '',
  summary: '',
  verified: null,
};

const EMPTY_BROWSER: BrowserStatus = { active: false, browser: null, launched: false, port: null, url: null, title: null };
const EMPTY_STATS: DbStats = { conversations: 0, messages: 0, task_runs: 0, preferences: 0, audit_entries: 0 };
const EMPTY_SETTINGS: AppSettings = { voice_replies: false, voice_rate: 1 };

const NAV: { id: ViewId; label: string; icon: IconName }[] = [
  { id: 'chat', label: 'Chat', icon: 'chat' },
  { id: 'history', label: 'History', icon: 'history' },
  { id: 'memory', label: 'Memory', icon: 'memory' },
  { id: 'security', label: 'Security', icon: 'shield' },
  { id: 'settings', label: 'Settings', icon: 'settings' },
];

let toastSeq = 0;

/** Heights of the small bar; an approval question needs more room. */
const BAR_HEIGHT = 118;
const BAR_HEIGHT_APPROVAL = 470;

export default function App() {
  const [boot, setBoot] = useState<Bootstrap | null>(null);
  const [bootError, setBootError] = useState<string | null>(null);
  const [bootDone, setBootDone] = useState(false);
  const [showBoot, setShowBoot] = useState(true);

  const [bar, setBar] = useState(false);
  const [view, setView] = useState<ViewId>('chat');
  const [conversationId, setConversationId] = useState<string | null>(null);
  const [conversations, setConversations] = useState<ConversationRecord[]>([]);
  const [messages, setMessages] = useState<MessageRecord[]>([]);
  const [busy, setBusy] = useState(false);
  const [phase, setPhase] = useState<{ phase: string; message: string }>({ phase: 'idle', message: 'Ready' });
  const [activity, setActivity] = useState<ActivityState>(EMPTY_ACTIVITY);
  const [screenshot, setScreenshot] = useState<ScreenshotView | null>(null);
  const [rightOpen, setRightOpen] = useState(true);
  const [approval, setApproval] = useState<ApprovalRequest | null>(null);
  const [emergency, setEmergency] = useState<EmergencyView>({ active: false, reason: null });
  const [voice, setVoice] = useState<VoiceView>({ listening: false, speaking: false });
  const [browser, setBrowser] = useState<BrowserStatus>(EMPTY_BROWSER);
  const [permissions, setPermissions] = useState<PermissionView[]>([]);
  const [provider, setProvider] = useState<ProviderView | null>(null);
  const [appSettings, setAppSettings] = useState<AppSettings>(EMPTY_SETTINGS);
  const [preferences, setPreferences] = useState<PreferenceRecord[]>([]);
  const [stats, setStats] = useState<DbStats>(EMPTY_STATS);
  const [allowlist, setAllowlist] = useState<AppAllowlistRecord[]>([]);
  const [domain, setDomain] = useState<DomainPolicyView>({ restricted: false, domains: [] });
  const [audit, setAudit] = useState<AuditRecord[]>([]);
  const [tasks, setTasks] = useState<TaskRunRecord[]>([]);
  const [tasksLoading, setTasksLoading] = useState(false);
  const [allowedRoots, setAllowedRoots] = useState<string[]>([]);
  const [tools, setTools] = useState<string[]>([]);
  const [ocrAvailable, setOcrAvailable] = useState(false);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const conversationIdRef = useRef<string | null>(null);
  const busyRef = useRef(false);
  /** An instruction that replaces the running task as soon as it has stopped. */
  const nextRef = useRef<string | null>(null);
  const emergencyRef = useRef<EmergencyView>({ active: false, reason: null });
  const approvalRef = useRef<ApprovalRequest | null>(null);
  const sendRef = useRef<((text: string) => Promise<void>) | null>(null);

  useEffect(() => {
    conversationIdRef.current = conversationId;
  }, [conversationId]);
  useEffect(() => {
    busyRef.current = busy;
  }, [busy]);
  useEffect(() => {
    emergencyRef.current = emergency;
  }, [emergency]);
  useEffect(() => {
    approvalRef.current = approval;
  }, [approval]);

  const pushToast = useCallback((kind: ToastKind, message: string) => {
    const id = ++toastSeq;
    setToasts((prev) => [...prev.slice(-3), { id, kind, message }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, kind === 'error' ? 7000 : 4500);
  }, []);

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const applyBootstrap = useCallback((b: Bootstrap) => {
    setBoot(b);
    setConversations(b.conversations);
    setProvider(b.provider);
    setPermissions(b.permissions);
    setAllowlist(b.app_allowlist);
    setDomain({ restricted: b.domain_restricted, domains: b.domain_allowlist });
    setPreferences(b.preferences);
    setAppSettings(b.app_settings);
    setEmergency(b.emergency);
    setVoice(b.voice);
    setBrowser(b.browser);
    setOcrAvailable(b.ocr_available);
    setTasks(b.recent_tasks);
    setAudit(b.audit);
    setStats(b.stats);
    setTools(b.tools);
    const home = b.paths.home;
    setAllowedRoots([
      b.paths.workspace,
      b.paths.desktop,
      b.paths.documents,
      b.paths.downloads,
      `${home}\\Pictures`,
      `${home}\\Videos`,
      `${home}\\Music`,
    ]);
    if (conversationIdRef.current && !b.conversations.some((c) => c.id === conversationIdRef.current)) {
      conversationIdRef.current = null;
      setConversationId(null);
      setMessages([]);
    }
  }, []);

  // ---- Startup --------------------------------------------------------------

  useEffect(() => {
    let cancelled = false;
    const started = Date.now();
    (async () => {
      try {
        const b = await api.bootstrap();
        if (cancelled) return;
        applyBootstrap(b);
        const wait = Math.max(0, 1600 - (Date.now() - started));
        window.setTimeout(() => {
          if (!cancelled) setBootDone(true);
        }, wait);
        window.setTimeout(() => {
          if (!cancelled) setShowBoot(false);
        }, wait + 650);
      } catch (err) {
        if (!cancelled) setBootError(errorText(err));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [applyBootstrap]);

  // ---- Refreshers -----------------------------------------------------------

  const refreshSide = useCallback(async () => {
    try {
      const [c, t, a, p, v, b, pol] = await Promise.all([
        api.listConversations(),
        api.listTasks(60),
        api.listAudit(80),
        api.listPreferences(),
        api.voiceStatus(),
        api.browserStatus(),
        api.getPolicy(),
      ]);
      setConversations(c);
      setTasks(t);
      setAudit(a);
      setPreferences(p);
      setVoice(v);
      setBrowser(b);
      setAllowedRoots(pol.allowed_roots);
      setDomain(pol.domain);
    } catch {
      // A silent refresh must never interrupt the user.
    }
  }, []);

  const refreshTasks = useCallback(async () => {
    setTasksLoading(true);
    try {
      setTasks(await api.listTasks(60));
    } catch (err) {
      pushToast('error', errorText(err));
    } finally {
      setTasksLoading(false);
    }
  }, [pushToast]);

  const refreshAudit = useCallback(async () => {
    try {
      setAudit(await api.listAudit(150));
    } catch {
      // ignore
    }
  }, []);

  // ---- Conversations --------------------------------------------------------

  const openConversation = useCallback(
    async (id: string) => {
      conversationIdRef.current = id;
      setConversationId(id);
      setActivity(EMPTY_ACTIVITY);
      setScreenshot(null);
      try {
        setMessages(await api.getMessages(id, 500));
      } catch (err) {
        pushToast('error', errorText(err));
      }
    },
    [pushToast],
  );

  const newChat = useCallback(() => {
    conversationIdRef.current = null;
    setConversationId(null);
    setMessages([]);
    setActivity(EMPTY_ACTIVITY);
    setScreenshot(null);
    setView('chat');
  }, []);

  const deleteConversation = useCallback(
    async (id: string) => {
      try {
        await api.deleteConversation(id);
        setConversations((prev) => prev.filter((c) => c.id !== id));
        if (conversationIdRef.current === id) newChat();
      } catch (err) {
        pushToast('error', errorText(err));
      }
    },
    [newChat, pushToast],
  );

  // ---- Sending --------------------------------------------------------------

  const handleSend = useCallback(
    async (raw: string) => {
      const text = raw.trim();
      if (!text) return;
      if (busyRef.current) {
        if (approvalRef.current) {
          pushToast('info', 'Please answer the question first.');
          return;
        }
        nextRef.current = text;
        void api.cancelTask().catch((err) => pushToast('error', errorText(err)));
        return;
      }
      if (emergencyRef.current.active) {
        pushToast('error', 'Emergency stop is active. Press Resume before you send a new request.');
        return;
      }
      const cid = conversationIdRef.current ?? crypto.randomUUID();
      if (!conversationIdRef.current) {
        conversationIdRef.current = cid;
        setConversationId(cid);
      }
      setView('chat');
      busyRef.current = true;
      setBusy(true);
      setApproval(null);
      setScreenshot(null);
      setRightOpen(true);
      setActivity({ ...EMPTY_ACTIVITY, active: true, goal: text });
      setPhase({ phase: 'planning', message: 'Understanding your request…' });

      const optimistic: MessageRecord = {
        id: -Date.now(),
        conversation_id: cid,
        role: 'user',
        content: text,
        metadata: null,
        created_at: new Date().toISOString(),
      };
      setMessages((prev) => [...prev, optimistic]);

      try {
        const result = await api.sendMessage(cid, text);
        if (conversationIdRef.current === cid) {
          try {
            setMessages(await api.getMessages(cid, 500));
          } catch {
            // The events already delivered the reply.
          }
        }
        if (result.status === 'cancelled') {
          setPhase({ phase: 'idle', message: 'Stopped' });
        }
      } catch (err) {
        pushToast('error', errorText(err));
        try {
          setMessages(await api.getMessages(cid, 500));
        } catch {
          setMessages((prev) => prev.filter((m) => m.id > 0));
        }
      } finally {
        busyRef.current = false;
        setBusy(false);
        setActivity((prev) => ({ ...prev, active: false }));
        void api
          .voiceStatus()
          .then(setVoice)
          .catch(() => undefined);
        void refreshSide();
        const next = nextRef.current;
        nextRef.current = null;
        if (next) void sendRef.current?.(next);
      }
    },
    [pushToast, refreshSide],
  );

  useEffect(() => {
    sendRef.current = handleSend;
  }, [handleSend]);

  // ---- Approvals and emergency ---------------------------------------------

  const respondApproval = useCallback(
    async (decision: ApprovalDecision) => {
      const current = approvalRef.current;
      if (!current) return;
      approvalRef.current = null;
      setApproval(null);
      setPhase({ phase: 'executing', message: decision === 'deny' ? 'Continuing after denial…' : 'Approved. Continuing…' });
      try {
        await api.respondApproval(current.id, decision);
      } catch (err) {
        pushToast('error', errorText(err));
      }
    },
    [pushToast],
  );

  const triggerStop = useCallback(async () => {
    nextRef.current = null;
    try {
      const result = await api.emergencyStop();
      approvalRef.current = null;
      setApproval(null);
      setEmergency(result);
      setVoice({ listening: false, speaking: false });
    } catch (err) {
      pushToast('error', errorText(err));
    }
  }, [pushToast]);

  const resume = useCallback(async () => {
    try {
      const result = await api.clearEmergencyStop();
      setEmergency(result);
      setPhase({ phase: 'idle', message: 'Ready' });
    } catch (err) {
      pushToast('error', errorText(err));
    }
  }, [pushToast]);

  const cancelTask = useCallback(async () => {
    nextRef.current = null;
    try {
      await api.cancelTask();
    } catch (err) {
      pushToast('error', errorText(err));
    }
  }, [pushToast]);

  // ---- Small bar ------------------------------------------------------------

  const openBar = useCallback(() => {
    setBar(true);
    void api
      .windowBar(approvalRef.current ? BAR_HEIGHT_APPROVAL : BAR_HEIGHT, true)
      .catch((err) => pushToast('error', errorText(err)));
  }, [pushToast]);

  const closeBar = useCallback(() => {
    setBar(false);
    void api.windowBar(null, true).catch((err) => pushToast('error', errorText(err)));
  }, [pushToast]);

  const approvalOpen = approval !== null;
  useEffect(() => {
    if (bar) void api.windowBar(approvalOpen ? BAR_HEIGHT_APPROVAL : BAR_HEIGHT, false).catch(() => undefined);
  }, [bar, approvalOpen]);

  useEffect(() => {
    const listening = listenBar(openBar);
    return () => void listening.then((stop) => stop()).catch(() => undefined);
  }, [openBar]);

  const voiceHintRef = useRef(false);
  const startListening = useCallback(async () => {
    if (emergencyRef.current.active) return;
    try {
      await api.startListening();
      const setup = await api.voiceSetupStatus();
      if (!setup.installed && setup.percent === null && !voiceHintRef.current) {
        voiceHintRef.current = true;
        pushToast('info', 'NEXUS can hear you better: select “Download better voice” in Settings.');
      }
    } catch (err) {
      pushToast('error', errorText(err));
    }
  }, [pushToast]);

  const stopListening = useCallback(() => {
    void api.stopListening().catch(() => undefined);
  }, []);

  const stopSpeaking = useCallback(() => {
    void api.stopSpeaking().catch(() => undefined);
    setVoice((prev) => ({ ...prev, speaking: false }));
  }, []);

  // ---- Engine events --------------------------------------------------------

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let disposed = false;

    const handleEvent = (ev: AgentEvent) => {
      switch (ev.type) {
        case 'turn_started':
          if (conversationIdRef.current === null) {
            conversationIdRef.current = ev.conversation_id;
            setConversationId(ev.conversation_id);
          }
          setActivity({ ...EMPTY_ACTIVITY, active: true, goal: ev.instruction });
          break;
        case 'status':
          setPhase({ phase: ev.phase, message: ev.message });
          if (ev.phase === 'idle') {
            busyRef.current = false;
            setBusy(false);
          }
          break;
        case 'plan_created':
          setActivity((prev) => {
            const steps: StepView[] = ev.steps.map((step, index) => ({
              index,
              step,
              status: 'pending',
              summary: null,
              error: null,
              verified: null,
              attempts: 0,
            }));
            return {
              ...prev,
              active: steps.length > 0,
              taskId: ev.task_id,
              goal: ev.goal || prev.goal,
              source: ev.source,
              steps,
              notes: ev.notes,
              summary: steps.length === 0 && ev.reply ? ev.reply : prev.summary,
            };
          });
          break;
        case 'step_updated':
          setActivity((prev) => {
            const steps = [...prev.steps];
            steps[ev.index] = {
              index: ev.index,
              step: ev.step,
              status: ev.status as StepView['status'],
              summary: ev.summary,
              error: ev.error,
              verified: ev.verified,
              attempts: ev.attempts,
            };
            return { ...prev, taskId: ev.task_id, active: true, steps };
          });
          break;
        case 'approval_requested':
          approvalRef.current = ev.request;
          setApproval(ev.request);
          setPhase({ phase: 'waiting', message: 'Waiting for your approval…' });
          break;
        case 'approval_resolved':
          if (approvalRef.current?.id === ev.id) {
            approvalRef.current = null;
            setApproval(null);
          }
          break;
        case 'assistant_message':
          if (conversationIdRef.current === ev.conversation_id) {
            setMessages((prev) => {
              if (prev.some((m) => m.id === ev.message_id)) return prev;
              return [
                ...prev,
                {
                  id: ev.message_id,
                  conversation_id: ev.conversation_id,
                  role: 'assistant',
                  content: ev.content,
                  metadata: null,
                  created_at: new Date().toISOString(),
                },
              ];
            });
          }
          break;
        case 'task_finished':
          setActivity((prev) => ({
            ...prev,
            active: false,
            status: ev.status,
            summary: ev.summary,
            verified: ev.verified,
          }));
          break;
        case 'screenshot':
          setScreenshot({
            taskId: ev.task_id,
            source: ev.source,
            dataUrl: ev.data_url,
            width: ev.width,
            height: ev.height,
            savedPath: ev.saved_path,
          });
          setRightOpen(true);
          break;
        case 'voice_state':
          setVoice((prev) => ({
            ...prev,
            // The microphone stays on while NEXUS speaks.
            listening: ev.state === 'listening' || (ev.state === 'speaking' && prev.listening),
            speaking: ev.state === 'speaking',
          }));
          break;
        case 'transcript':
          if (ev.final && ev.text.trim()) {
            if (approvalRef.current || emergencyRef.current.active) {
              pushToast('info', 'NEXUS is waiting for a click. The voice command was not sent.');
            } else if (busyRef.current && /^(stop|cancel|never ?mind)[.!]*$/i.test(ev.text.trim())) {
              void cancelTask();
            } else {
              pushToast('info', `Heard: “${ev.text.trim()}”`);
              void sendRef.current?.(ev.text);
            }
          }
          break;
        case 'audit':
          setAudit((prev) =>
            [
              {
                id: Date.now() + Math.random(),
                ts: new Date().toISOString(),
                actor: 'agent',
                action: ev.action,
                target: ev.target,
                outcome: ev.outcome,
                detail: ev.detail,
              },
              ...prev,
            ].slice(0, 90),
          );
          break;
        case 'emergency_stop':
          setEmergency({ active: ev.active, reason: ev.reason });
          if (ev.active) {
            approvalRef.current = null;
            setApproval(null);
            setVoice({ listening: false, speaking: false });
            pushToast('error', 'Emergency stop is active. All agent actions are blocked.');
          } else {
            pushToast('success', 'NEXUS resumed. You can send new instructions.');
          }
          break;
        case 'info':
          pushToast('info', ev.message);
          break;
        case 'error':
          pushToast('error', ev.message);
          break;
        default:
          break;
      }
    };

    (async () => {
      try {
        const fn = await listenEvents(handleEvent);
        if (disposed) fn();
        else unlisten = fn;
      } catch {
        // Running in a plain browser without Tauri: events are unavailable.
      }
    })();

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, [cancelTask, pushToast]);

  // Sync side data when a view opens.
  useEffect(() => {
    if (view === 'history') void refreshTasks();
    if (view === 'security') {
      void refreshAudit();
      // Permissions may have changed through "Always allow" in a dialog.
      void api
        .getPermissions()
        .then(setPermissions)
        .catch(() => undefined);
      void api
        .getPolicy()
        .then((pol) => {
          setAllowedRoots(pol.allowed_roots);
          setDomain(pol.domain);
        })
        .catch(() => undefined);
    }
    if (view === 'memory') {
      void refreshSide();
      void api
        .memoryStats()
        .then(setStats)
        .catch(() => undefined);
    }
  }, [view, refreshTasks, refreshAudit, refreshSide]);

  // ---- Memory wipe handling -------------------------------------------------

  const onWiped = useCallback(
    async (scope: 'memory' | 'all') => {
      if (scope === 'all') {
        try {
          const b = await api.bootstrap();
          applyBootstrap(b);
          newChat();
          setView('chat');
        } catch (err) {
          pushToast('error', errorText(err));
        }
        return;
      }
      setPreferences([]);
      setConversations([]);
      setTasks([]);
      setMessages([]);
      conversationIdRef.current = null;
      setConversationId(null);
      setActivity(EMPTY_ACTIVITY);
      try {
        setAudit(await api.listAudit(150));
      } catch {
        // ignore
      }
    },
    [applyBootstrap, newChat, pushToast],
  );

  const modelLabel = useMemo(() => {
    if (!provider || provider.offline) return 'Offline planner';
    return provider.active_name ?? provider.resolved_model ?? 'AI model';
  }, [provider]);

  const phaseMessage = phase.message || 'Ready';

  if (bar) {
    const lastReply = messages.filter((m) => m.role === 'assistant').pop()?.content;
    const status =
      (emergency.active && 'Emergency stop is active. Press Resume to continue.') ||
      toasts[toasts.length - 1]?.message ||
      (busy && phaseMessage) ||
      lastReply ||
      (voice.listening ? 'Listening… just speak.' : 'Esc twice stops NEXUS. Every sensitive step still asks first.');
    return (
      <div className="app">
        <BarView
          busy={busy}
          status={status}
          voice={voice}
          emergency={emergency}
          onSend={(text) => void handleSend(text)}
          onStop={() => void cancelTask()}
          onResume={() => void resume()}
          onStartListening={() => void startListening()}
          onStopListening={stopListening}
          onExpand={closeBar}
        />
        {approval && <ApprovalModal request={approval} onRespond={(d) => void respondApproval(d)} />}
      </div>
    );
  }

  return (
    <div className="app">
      <TitleBar version={boot?.app_version ?? '0.1.0'} phase={{ phase: phase.phase, message: phaseMessage }} busy={busy} voice={voice} onBar={openBar} />

      <div className="shell">
        <nav className="rail" aria-label="Main sections">
          <div className="rail-nav">
            {NAV.map((item) => (
              <button
                key={item.id}
                className={`rail-item ${view === item.id ? 'is-active' : ''}`}
                onClick={() => setView(item.id)}
                data-testid={`nav-${item.id}`}
                title={item.label}
                aria-current={view === item.id ? 'page' : undefined}
              >
                <span className="rail-icon">
                  <Icon name={item.icon} size={19} />
                </span>
                <span className="rail-label">{item.label}</span>
                {item.id === 'security' && emergency.active && <span className="rail-alert" />}
              </button>
            ))}
          </div>

          <div className="rail-bottom">
            {(voice.listening || voice.speaking) && (
              <button
                className={`rail-voice ${voice.listening ? 'is-listening' : 'is-speaking'}`}
                title={voice.listening ? 'Listening — click to stop' : 'Speaking — click to interrupt'}
                onClick={() => {
                  if (voice.listening) stopListening();
                  if (voice.speaking) stopSpeaking();
                }}
              >
                <Icon name={voice.listening ? 'mic' : 'volume'} size={16} />
                <span>{voice.listening ? 'Hearing' : 'Voice'}</span>
              </button>
            )}
            {emergency.active ? (
              <button className="rail-stop is-resume" onClick={() => void resume()} title="Resume NEXUS" data-testid="rail-resume">
                <Icon name="play" size={16} />
                <span>Resume</span>
              </button>
            ) : (
              <button
                className="rail-stop"
                onClick={() => void triggerStop()}
                title="Emergency stop — cancels everything now (Ctrl+Alt+Shift+X)"
                aria-label="Emergency stop"
                data-testid="stop-button"
              >
                <span className="stop-oct">
                  <Icon name="stop" size={13} />
                </span>
                <span>STOP</span>
              </button>
            )}
          </div>
        </nav>

        <main className="content">
          {view === 'chat' && (
            <div className="chat-shell">
              <ChatView
                conversations={conversations}
                conversationId={conversationId}
                messages={messages}
                busy={busy}
                phase={phase}
                emergency={emergency}
                voice={voice}
                modelLabel={modelLabel}
                offline={provider?.offline ?? true}
                activityVisible={rightOpen}
                onSelectConversation={(id) => void openConversation(id)}
                onNewChat={newChat}
                onDeleteConversation={(id) => void deleteConversation(id)}
                onSend={(text) => void handleSend(text)}
                onCancel={() => void cancelTask()}
                onResume={() => void resume()}
                onStartListening={() => void startListening()}
                onStopListening={stopListening}
                onStopSpeaking={stopSpeaking}
                onShowActivity={() => setRightOpen((v) => !v)}
              />
              {rightOpen && (
                <ActivityPanel
                  activity={activity}
                  screenshot={screenshot}
                  voice={voice}
                  busy={busy}
                  onClose={() => setRightOpen(false)}
                  onStop={() => void cancelTask()}
                  onClearScreenshot={() => setScreenshot(null)}
                />
              )}
            </div>
          )}

          {view === 'history' && (
            <HistoryView tasks={tasks} loading={tasksLoading} onRefresh={() => void refreshTasks()} notify={pushToast} />
          )}

          {view === 'memory' && (
            <MemoryView
              preferences={preferences}
              stats={stats}
              onPreferences={setPreferences}
              onStats={setStats}
              onWiped={(scope) => void onWiped(scope)}
              notify={pushToast}
            />
          )}

          {view === 'security' && (
            <SecurityView
              permissions={permissions}
              onPermissions={setPermissions}
              allowlist={allowlist}
              onAllowlist={setAllowlist}
              domain={domain}
              onDomain={(d) => {
                setDomain(d);
                void refreshAudit();
              }}
              audit={audit}
              onRefreshAudit={() => void refreshAudit()}
              emergency={emergency}
              onResume={() => void resume()}
              allowedRoots={allowedRoots}
              notify={pushToast}
            />
          )}

          {view === 'settings' && provider && boot && (
            <SettingsView
              provider={provider}
              onProvider={setProvider}
              appSettings={appSettings}
              onAppSettings={setAppSettings}
              browser={browser}
              onBrowser={setBrowser}
              voice={voice}
              paths={boot.paths}
              tools={tools}
              ocrAvailable={ocrAvailable}
              version={boot.app_version}
              notify={pushToast}
            />
          )}
        </main>
      </div>

      {approval && <ApprovalModal request={approval} onRespond={(d) => void respondApproval(d)} />}

      <div className="toasts" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className={`toast toast-${t.kind}`} data-testid="toast">
            <span className="toast-icon">
              <Icon name={t.kind === 'error' ? 'alert' : t.kind === 'success' ? 'check' : 'spark'} size={15} />
            </span>
            <span className="toast-msg">{t.message}</span>
            <button className="toast-x" onClick={() => dismissToast(t.id)} aria-label="Dismiss notification">
              <Icon name="x" size={13} />
            </button>
          </div>
        ))}
      </div>

      {showBoot && <BootScreen leaving={bootDone} error={bootError} version={boot?.app_version ?? '0.1.0'} />}
    </div>
  );
}

export { NexusMark };
