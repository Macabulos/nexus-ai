import { useEffect, useRef, useState } from 'react';
import { Icon, NexusMark } from '../icons';
import { formatClock, relativeTime } from '../format';
import type { ConversationRecord, EmergencyView, MessageRecord, VoiceView } from '../types';

interface Props {
  conversations: ConversationRecord[];
  conversationId: string | null;
  messages: MessageRecord[];
  busy: boolean;
  phase: { phase: string; message: string };
  emergency: EmergencyView;
  voice: VoiceView;
  modelLabel: string;
  offline: boolean;
  activityVisible: boolean;
  onSelectConversation: (id: string) => void;
  onNewChat: () => void;
  onDeleteConversation: (id: string) => void;
  onSend: (text: string) => void;
  onCancel: () => void;
  onResume: () => void;
  onStartListening: () => void;
  onStopListening: () => void;
  onStopSpeaking: () => void;
  onShowActivity: () => void;
}

const SUGGESTIONS: { label: string; hint: string }[] = [
  { label: 'Take a screenshot', hint: 'screen' },
  { label: "What's on my screen?", hint: 'vision' },
  { label: 'List open windows', hint: 'system' },
  { label: 'Open Notepad and type Hello world', hint: 'apps' },
  { label: 'Search the web for Rust tutorials', hint: 'browser' },
  { label: 'Create a folder called Projects on my desktop', hint: 'files' },
  { label: 'Copy hello world to the clipboard', hint: 'clipboard' },
  { label: 'Remember that I prefer short answers', hint: 'memory' },
];

function lineClass(line: string): string {
  const first = line.trim().charAt(0);
  if (first === '✓' || first === '✗' || first === '⊘' || first === '■' || first === '•') return 'report-line';
  if (line.startsWith('Note:')) return 'report-note';
  if (line.startsWith('Done.')) return 'report-head';
  if (line.startsWith('Partly done.') || line.startsWith('The task did not complete') || line.startsWith('Stopped.')) {
    return 'report-head';
  }
  return '';
}

function MessageText({ content }: { content: string }) {
  const lines = content.split('\n');
  return (
    <div className="msg-text">
      {lines.map((line, i) => {
        const cls = lineClass(line);
        return line.trim() === '' ? (
          <div key={i} className="msg-gap" />
        ) : (
          <div key={i} className={`msg-line ${cls}`}>
            {line}
          </div>
        );
      })}
    </div>
  );
}

export default function ChatView(props: Props) {
  const {
    conversations,
    conversationId,
    messages,
    busy,
    phase,
    emergency,
    voice,
    modelLabel,
    offline,
    activityVisible,
    onSelectConversation,
    onNewChat,
    onDeleteConversation,
    onSend,
    onCancel,
    onResume,
    onStartListening,
    onStopListening,
    onStopSpeaking,
    onShowActivity,
  } = props;

  const [text, setText] = useState('');
  const listRef = useRef<HTMLDivElement | null>(null);
  const inputRef = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    const el = listRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [messages.length, busy, props.conversationId]);

  useEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 168)}px`;
  }, [text]);

  const submit = () => {
    const value = text.trim();
    if (!value || busy || emergency.active) return;
    setText('');
    onSend(value);
  };

  const activeConversation = conversations.find((c) => c.id === conversationId) ?? null;
  const canSend = !busy && !emergency.active && text.trim().length > 0;

  return (
    <div className="chat-layout">
      {/* Conversation list */}
      <aside className="convo-rail">
        <div className="convo-head">
          <span className="section-label">Conversations</span>
          <button className="icon-btn" onClick={onNewChat} title="New conversation" aria-label="New conversation" data-testid="new-chat">
            <Icon name="plus" size={16} />
          </button>
        </div>
        <div className="convo-list">
          {conversations.length === 0 && <div className="convo-empty">No conversations yet. Your chats are saved on this PC only.</div>}
          {conversations.map((c) => (
            <button
              key={c.id}
              className={`convo ${c.id === conversationId ? 'is-active' : ''}`}
              onClick={() => onSelectConversation(c.id)}
              data-testid="conversation"
            >
              <span className="convo-title">{c.title}</span>
              <span className="convo-meta">
                {c.message_count} message{c.message_count === 1 ? '' : 's'} · {relativeTime(c.updated_at)}
              </span>
              <span
                className="convo-del"
                role="button"
                tabIndex={-1}
                title="Delete conversation"
                onClick={(e) => {
                  e.stopPropagation();
                  onDeleteConversation(c.id);
                }}
              >
                <Icon name="trash" size={13} />
              </span>
            </button>
          ))}
        </div>
        <div className="convo-foot">
          <Icon name="lock" size={12} />
          <span>History stays on this PC.</span>
        </div>
      </aside>

      {/* Chat column */}
      <section className="chat-main">
        <div className="chat-head">
          <div className="chat-head-title">
            <h1>{activeConversation?.title ?? 'New conversation'}</h1>
            <div className="chat-head-sub">
              <span className={`model-chip ${offline ? 'is-offline' : 'is-model'}`}>
                <span className="model-dot" />
                {modelLabel}
              </span>
              <span className="chat-head-hint">Sensitive actions always ask first.</span>
            </div>
          </div>
          <button className={`btn small ${activityVisible ? 'secondary' : 'ghost'}`} onClick={onShowActivity} data-testid="toggle-activity">
            <Icon name="activity" size={15} /> Activity
          </button>
        </div>

        <div className="msg-list" ref={listRef} data-testid="messages">
          {messages.length === 0 && !busy && (
            <div className="hero">
              <div className="hero-mark">
                <NexusMark size={64} withTile />
              </div>
              <h2>What should we do on your PC?</h2>
              <p>
                Describe a task in your own words. NEXUS breaks it into steps, asks before anything sensitive, does the work and checks
                each result before it reports back.
              </p>
              <div className="hero-chips">
                {SUGGESTIONS.map((s) => (
                  <button
                    key={s.label}
                    className="chip"
                    disabled={emergency.active}
                    onClick={() => onSend(s.label)}
                    data-testid="suggestion"
                  >
                    <span className="chip-hint">{s.hint}</span>
                    <span>{s.label}</span>
                  </button>
                ))}
              </div>
              <div className="hero-foot">
                <span>
                  <kbd>Enter</kbd> send
                </span>
                <span>
                  <kbd>Shift</kbd>+<kbd>Enter</kbd> new line
                </span>
                <span>
                  <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>X</kbd> emergency stop
                </span>
              </div>
            </div>
          )}

          {messages.map((m) => {
            const isUser = m.role === 'user';
            const isAssistant = m.role === 'assistant';
            return (
              <article
                key={`${m.id}-${m.created_at}`}
                className={`msg ${isUser ? 'user' : isAssistant ? 'assistant' : 'system'}`}
                data-testid="message"
                data-role={m.role}
              >
                {isAssistant && (
                  <div className="msg-avatar">
                    <NexusMark size={22} />
                  </div>
                )}
                <div className="msg-body">
                  <div className="msg-meta">
                    <span className="msg-author">{isUser ? 'You' : isAssistant ? 'NEXUS' : 'System'}</span>
                    <span className="msg-time">{formatClock(m.created_at)}</span>
                  </div>
                  <div className="msg-bubble">
                    <MessageText content={m.content} />
                  </div>
                </div>
              </article>
            );
          })}

          {busy && (
            <article className="msg assistant is-typing" data-testid="typing">
              <div className="msg-avatar">
                <NexusMark size={22} />
              </div>
              <div className="msg-body">
                <div className="msg-meta">
                  <span className="msg-author">NEXUS</span>
                  <span className="msg-time">{phase.message}</span>
                </div>
                <div className="msg-bubble typing-bubble">
                  <span className="typing-dot" />
                  <span className="typing-dot" />
                  <span className="typing-dot" />
                  <span className="typing-text">{phase.message}</span>
                </div>
              </div>
            </article>
          )}
        </div>

        {/* Composer */}
        <div className="composer-wrap">
          {emergency.active && (
            <div className="banner banner-stop" data-testid="emergency-banner">
              <Icon name="alert" size={16} />
              <div className="banner-text">
                <strong>Emergency stop is active.</strong>
                <span>{emergency.reason ?? 'NEXUS stopped all actions.'} Press Resume to allow new instructions.</span>
              </div>
              <button className="btn secondary small" onClick={onResume} data-testid="resume-button">
                Resume
              </button>
            </div>
          )}

          {voice.speaking && (
            <div className="banner banner-voice">
              <Icon name="volume" size={15} />
              <span className="banner-text">NEXUS is speaking the answer aloud.</span>
              <button className="btn ghost small" onClick={onStopSpeaking}>
                Stop speaking
              </button>
            </div>
          )}

          <div className={`composer ${voice.listening ? 'is-listening' : ''} ${emergency.active ? 'is-blocked' : ''}`}>
            <textarea
              ref={inputRef}
              data-testid="composer"
              className="composer-input"
              rows={1}
              value={text}
              placeholder={
                emergency.active
                  ? 'Emergency stop is active. Press Resume to continue.'
                  : busy
                    ? 'NEXUS is working… you can type your next instruction.'
                    : 'Tell NEXUS what to do…  Try “Read the page” or “Click the Save button”'
              }
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey) {
                  e.preventDefault();
                  submit();
                }
              }}
              disabled={emergency.active}
              aria-label="Message NEXUS"
            />

            <div className="composer-actions">
              <button
                type="button"
                className={`mic-btn ${voice.listening ? 'is-listening' : ''}`}
                data-testid="mic"
                title="Hold to talk (offline speech recognition)"
                aria-label="Hold to talk"
                aria-pressed={voice.listening}
                disabled={emergency.active}
                onPointerDown={(e) => {
                  e.preventDefault();
                  if (!voice.listening) onStartListening();
                }}
                onPointerUp={() => onStopListening()}
                onPointerCancel={() => onStopListening()}
                onPointerLeave={() => {
                  if (voice.listening) onStopListening();
                }}
              >
                <Icon name="mic" size={18} />
              </button>

              {busy ? (
                <button className="send-btn is-stop" onClick={onCancel} title="Stop the current task" data-testid="cancel-task">
                  <Icon name="stop" size={13} />
                  <span>Stop</span>
                </button>
              ) : (
                <button className="send-btn" onClick={submit} disabled={!canSend} title="Send (Enter)" data-testid="send">
                  <Icon name="send" size={16} />
                  <span>Send</span>
                </button>
              )}
            </div>

            {voice.listening && (
              <div className="listening-strip" data-testid="listening">
                <span className="pulse-dot" /> Listening… speak now, then release the microphone button.
              </div>
            )}
          </div>

          <div className="composer-foot">
            <span>
              <Icon name="shield" size={12} /> You stay in control: every sensitive step needs your approval.
            </span>
            <span className="composer-foot-right">{voice.listening ? 'Release to finish' : busy ? phase.message : 'Ready'}</span>
          </div>
        </div>
      </section>
    </div>
  );
}
