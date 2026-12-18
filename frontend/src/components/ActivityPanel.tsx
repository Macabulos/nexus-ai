import { Icon, NexusMark } from '../icons';
import { truncate } from '../format';
import type { ActivityState, ScreenshotView, StepView, VoiceView } from '../types';

interface Props {
  activity: ActivityState;
  screenshot: ScreenshotView | null;
  voice: VoiceView;
  busy: boolean;
  onClose: () => void;
  onStop: () => void;
  onClearScreenshot: () => void;
}

function StepStatusIcon({ status, verified }: { status: StepView['status']; verified: boolean | null }) {
  if (status === 'running') return <span className="spinner step-spinner" />;
  if (status === 'pending' || status === 'skipped') return <span className="step-dot" />;
  if (status === 'completed') {
    return verified ? (
      <span className="step-badge ok">
        <Icon name="check" size={11} strokeWidth={2.8} />
      </span>
    ) : (
      <span className="step-badge partial">
        <span />
      </span>
    );
  }
  if (status === 'failed') {
    return (
      <span className="step-badge bad">
        <Icon name="x" size={11} strokeWidth={2.8} />
      </span>
    );
  }
  if (status === 'denied') {
    return (
      <span className="step-badge denied">
        <Icon name="lock" size={11} strokeWidth={2.2} />
      </span>
    );
  }
  return (
    <span className="step-badge stopped">
      <Icon name="stop" size={9} />
    </span>
  );
}

function stepTone(step: StepView): string {
  if (step.status === 'running') return 'is-running';
  if (step.status === 'completed') return step.verified ? 'is-ok' : 'is-partial';
  if (step.status === 'failed') return 'is-bad';
  if (step.status === 'denied') return 'is-denied';
  if (step.status === 'cancelled') return 'is-stopped';
  return 'is-pending';
}

/** Right-hand live activity panel: plan, step results, screenshot preview. */
export default function ActivityPanel({
  activity,
  screenshot,
  voice,
  busy,
  onClose,
  onStop,
  onClearScreenshot,
}: Props) {
  const hasActivity = activity.steps.length > 0 || activity.goal || activity.summary || activity.active;
  const statusLabel = activity.active
    ? activity.status === 'waiting'
      ? 'Waiting for you'
      : 'Running'
    : activity.status === 'completed'
      ? 'Completed'
      : activity.status === 'partial'
        ? 'Partly done'
        : activity.status === 'failed'
          ? 'Failed'
          : activity.status === 'cancelled'
            ? 'Stopped'
            : 'Idle';

  return (
    <aside className="activity" data-testid="activity">
      <div className="activity-head">
        <div className="activity-title">
          <span className={`live-dot ${activity.active ? 'is-live' : ''}`} />
          <span>Live activity</span>
        </div>
        <div className="activity-head-actions">
          {busy && (
            <button className="mini-btn" onClick={onStop} title="Stop the current task">
              <Icon name="stop" size={10} /> Stop
            </button>
          )}
          <button className="icon-btn" onClick={onClose} title="Hide the activity panel" aria-label="Hide the activity panel">
            <Icon name="x" size={15} />
          </button>
        </div>
      </div>

      <div className="activity-body">
        {(voice.listening || voice.speaking) && (
          <div className={`voice-card ${voice.listening ? 'is-listening' : 'is-speaking'}`}>
            <span className="pulse-dot" />
            <div>
              <strong>{voice.listening ? 'Listening' : 'Speaking'}</strong>
              <span>{voice.listening ? 'Speak now. Release the microphone button to stop.' : 'Click the speaker to interrupt.'}</span>
            </div>
          </div>
        )}

        {!hasActivity && (
          <div className="activity-empty">
            <NexusMark size={40} />
            <strong>No task yet</strong>
            <span>When you give NEXUS an instruction, its plan and each verified step appear here.</span>
          </div>
        )}

        {hasActivity && (
          <>
            <div className="activity-overview">
              <div className="activity-goal">{truncate(activity.goal || 'Working on your request', 120)}</div>
              <div className="activity-meta">
                <span className={`pill ${activity.active ? 'pill-accent' : activity.status === 'completed' ? 'pill-ok' : activity.status === 'failed' ? 'pill-bad' : 'pill-muted'}`}>
                  {statusLabel}
                </span>
                {activity.source && <span className="pill pill-muted">{activity.source === 'model' ? 'AI plan' : 'Offline plan'}</span>}
                {activity.verified === true && <span className="pill pill-ok">verified</span>}
                {activity.verified === false && !activity.active && <span className="pill pill-warn">not fully confirmed</span>}
              </div>
            </div>

            {activity.steps.length > 0 && (
              <ol className="steps">
                {activity.steps.map((step) => (
                  <li key={step.index} className={`step ${stepTone(step)}`} data-testid="step">
                    <div className="step-icon">
                      <StepStatusIcon status={step.status} verified={step.verified} />
                    </div>
                    <div className="step-main">
                      <div className="step-desc">
                        <span className="step-num">{step.index + 1}</span>
                        <span className="step-text">{step.step.description || step.step.tool}</span>
                      </div>
                      <div className="step-sub">
                        <code>{step.step.tool}</code>
                        {step.status === 'running' && <span className="step-state">running…</span>}
                        {step.status === 'pending' && <span className="step-state">queued</span>}
                        {step.attempts > 1 && <span className="step-state">attempt {step.attempts}</span>}
                        {step.status === 'completed' && (
                          <span className={`step-state ${step.verified ? 'ok' : 'warn'}`}>
                            {step.verified ? 'verified' : 'not confirmed'}
                          </span>
                        )}
                        {step.status === 'denied' && <span className="step-state bad">not allowed</span>}
                        {step.status === 'failed' && <span className="step-state bad">failed</span>}
                        {step.status === 'cancelled' && <span className="step-state">stopped</span>}
                      </div>
                      {(step.error || (step.summary && step.status !== 'pending' && step.status !== 'running')) && (
                        <div className={`step-output ${step.error ? 'is-error' : ''}`}>{truncate(step.error ?? step.summary ?? '', 420)}</div>
                      )}
                    </div>
                  </li>
                ))}
              </ol>
            )}

            {activity.notes.length > 0 && (
              <div className="activity-notes">
                {activity.notes.map((note, i) => (
                  <div className="note-row" key={i}>
                    <Icon name="alert" size={13} />
                    <span>{note}</span>
                  </div>
                ))}
              </div>
            )}

            {activity.summary && (
              <div className="activity-summary">
                <div className="section-label">Result</div>
                <p>{truncate(activity.summary, 900)}</p>
              </div>
            )}
          </>
        )}

        {screenshot && (
          <div className="shot" data-testid="screenshot">
            <div className="shot-head">
              <div className="section-label">
                <Icon name="image" size={13} /> {screenshot.source === 'browser' ? 'Browser preview' : 'Screen preview'}
              </div>
              <button className="icon-btn" onClick={onClearScreenshot} title="Hide the preview" aria-label="Hide the screenshot preview">
                <Icon name="x" size={13} />
              </button>
            </div>
            <div className="shot-frame">
              <img src={screenshot.dataUrl} alt="Screenshot captured by NEXUS" />
            </div>
            <div className="shot-meta">
              {screenshot.width}×{screenshot.height} px
              {screenshot.savedPath ? ` · saved to ${screenshot.savedPath}` : ''}
            </div>
          </div>
        )}
      </div>
    </aside>
  );
}
