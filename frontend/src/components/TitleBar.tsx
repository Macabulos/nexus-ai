import { Icon, NexusMark } from '../icons';
import { api } from '../api';
import type { VoiceView } from '../types';

interface Props {
  version: string;
  phase: { phase: string; message: string };
  busy: boolean;
  voice: VoiceView;
  onBar: () => void;
}

export default function TitleBar({ version, phase, busy, voice, onBar }: Props) {
  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar-brand" data-tauri-drag-region>
        <NexusMark size={20} />
        <span className="titlebar-name" data-tauri-drag-region>
          NEXUS
        </span>
        <span className="titlebar-ai" data-tauri-drag-region>
          AI
        </span>
        <span className="titlebar-version" data-tauri-drag-region>
          v{version}
        </span>
      </div>

      <div className="titlebar-status" data-tauri-drag-region>
        {busy ? (
          <span className="titlebar-phase is-busy">
            <span className="spinner" /> {phase.message}
          </span>
        ) : voice.listening ? (
          <span className="titlebar-phase is-listening">
            <span className="pulse-dot" /> Listening…
          </span>
        ) : voice.speaking ? (
          <span className="titlebar-phase is-speaking">
            <Icon name="volume" size={14} /> Speaking
          </span>
        ) : (
          <span className="titlebar-phase is-idle">{phase.message}</span>
        )}
      </div>

      <div className="titlebar-controls">
        <button
          className="win-btn"
          title="Small bar above your other apps (Ctrl+Shift+Space)"
          aria-label="Switch to the small bar"
          data-testid="open-bar"
          onClick={onBar}
        >
          <Icon name="spark" size={14} />
        </button>
        <button
          className="win-btn"
          title="Minimize"
          aria-label="Minimize window"
          onClick={() => api.windowMinimize().catch(() => undefined)}
        >
          <Icon name="minimize" size={15} />
        </button>
        <button
          className="win-btn"
          title="Maximize or restore"
          aria-label="Maximize or restore window"
          onClick={() => api.windowToggleMaximize().catch(() => undefined)}
        >
          <Icon name="maximize" size={13} />
        </button>
        <button
          className="win-btn win-close"
          title="Close"
          aria-label="Close NEXUS"
          onClick={() => api.windowClose().catch(() => undefined)}
        >
          <Icon name="x" size={15} />
        </button>
      </div>
    </header>
  );
}
