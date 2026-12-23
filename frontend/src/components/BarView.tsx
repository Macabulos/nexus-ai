import { useEffect, useRef, useState } from 'react';
import { Icon, NexusMark } from '../icons';
import type { EmergencyView, VoiceView } from '../types';

interface Props {
  busy: boolean;
  status: string;
  voice: VoiceView;
  emergency: EmergencyView;
  onSend: (text: string) => void;
  onStop: () => void;
  onResume: () => void;
  onStartListening: () => void;
  onStopListening: () => void;
  onExpand: () => void;
}

/** The small NEXUS that stays above other apps (Ctrl+Shift+Space). */
export default function BarView(props: Props) {
  const { busy, status, voice, emergency } = props;
  const [text, setText] = useState('');
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const focus = () => inputRef.current?.focus();
    focus();
    window.addEventListener('focus', focus);
    return () => window.removeEventListener('focus', focus);
  }, []);

  return (
    <div className="bar" data-testid="bar">
      <form
        className="bar-row"
        onSubmit={(e) => {
          e.preventDefault();
          if (!text.trim()) return;
          props.onSend(text);
          setText('');
        }}
      >
        <span className="bar-grip" data-tauri-drag-region title="Drag to move">
          <NexusMark size={22} />
        </span>
        <input
          ref={inputRef}
          className="composer-input"
          data-testid="bar-input"
          value={text}
          onChange={(e) => setText(e.target.value)}
          disabled={emergency.active}
          placeholder={busy ? 'Change your mind? Say or type what to do instead' : 'Say or type what to do'}
          aria-label="Message NEXUS"
        />
        <button
          type="button"
          className={`mic-btn ${voice.listening ? 'is-listening' : ''}`}
          title={voice.listening ? 'Turn the microphone off' : 'Turn the microphone on'}
          aria-label="Microphone"
          aria-pressed={voice.listening}
          disabled={emergency.active}
          onClick={() => (voice.listening ? props.onStopListening() : props.onStartListening())}
        >
          <Icon name="mic" size={18} />
        </button>
        {emergency.active ? (
          <button type="button" className="send-btn" onClick={props.onResume}>
            Resume
          </button>
        ) : busy ? (
          <button type="button" className="send-btn is-stop" onClick={props.onStop} title="Stop (Esc twice)" data-testid="bar-stop">
            <Icon name="stop" size={13} />
            <span>Stop</span>
          </button>
        ) : (
          <button className="send-btn" disabled={!text.trim()} title="Send (Enter)" aria-label="Send">
            <Icon name="send" size={16} />
          </button>
        )}
        <button
          type="button"
          className="win-btn"
          onClick={props.onExpand}
          title="Open the full window"
          aria-label="Open the full window"
          data-testid="bar-expand"
        >
          <Icon name="maximize" size={13} />
        </button>
      </form>
      <div className="bar-status" data-testid="bar-status" aria-live="polite">
        {busy && <span className="spinner" />}
        <span>{status}</span>
      </div>
    </div>
  );
}
