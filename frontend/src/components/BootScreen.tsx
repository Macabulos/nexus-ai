import { NexusMark } from '../icons';

interface Props {
  leaving: boolean;
  error: string | null;
  version: string;
}

/** Branded loading screen shown while NEXUS opens its local workspace. */
export default function BootScreen({ leaving, error, version }: Props) {
  return (
    <div className={`boot ${leaving ? 'boot-leaving' : ''}`} data-testid="boot">
      <div className="boot-grid" aria-hidden="true" />
      <div className="boot-glow" aria-hidden="true" />
      <div className="boot-core">
        <div className="boot-mark">
          <span className="boot-ring" aria-hidden="true" />
          <span className="boot-ring boot-ring-2" aria-hidden="true" />
          <NexusMark size={108} withTile />
        </div>
        <div className="boot-name">NEXUS</div>
        <div className="boot-sub">YOUR PERSONAL AI COMPUTER ASSISTANT</div>

        {error ? (
          <div className="boot-error" role="alert">
            <strong>NEXUS could not start</strong>
            <span>{error}</span>
          </div>
        ) : (
          <>
            <div className="boot-bar" aria-hidden="true">
              <span />
            </div>
            <div className="boot-hint">Opening the local workspace · loading security policy · connecting tools</div>
          </>
        )}
      </div>
      <div className="boot-foot">NEXUS AI v{version} · local-first · nothing leaves this PC without your permission</div>
    </div>
  );
}
