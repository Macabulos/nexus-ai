import { useEffect } from 'react';
import { Icon, NexusMark } from '../icons';
import type { ApprovalDecision, ApprovalRequest } from '../types';

interface Props {
  request: ApprovalRequest;
  onRespond: (decision: ApprovalDecision) => void;
}

/** Blocks the agent until the user allows or denies the action. */
export default function ApprovalModal({ request, onRespond }: Props) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onRespond('deny');
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onRespond]);

  const isPermission = request.kind === 'permission';
  return (
    <div className="modal-backdrop" data-testid="approval-modal">
      <div
        className={`modal approval ${isPermission ? 'is-permission' : 'is-confirm'}`}
        role="dialog"
        aria-modal="true"
        aria-labelledby="approval-title"
      >
        <div className="approval-head">
          <div className={`approval-icon ${isPermission ? 'perm' : 'confirm'}`}>
            <Icon name={isPermission ? 'shield' : 'alert'} size={24} />
          </div>
          <div className="approval-heading">
            <div className="approval-kind">{isPermission ? 'Permission request' : 'Confirmation needed'}</div>
            <h2 className="approval-title" id="approval-title">
              {request.title}
            </h2>
          </div>
        </div>

        <p className="approval-detail">{request.detail}</p>

        {(request.tool || request.args_preview) && (
          <div className="approval-context">
            {request.tool && (
              <div className="approval-row">
                <span className="label">Tool</span>
                <code>{request.tool}</code>
              </div>
            )}
            {request.args_preview && (
              <div className="approval-row">
                <span className="label">Arguments</span>
                <code className="args">{request.args_preview}</code>
              </div>
            )}
          </div>
        )}

        <div className="approval-note">
          <NexusMark size={14} />
          <span>NEXUS is paused and waits for your answer. Press Esc to deny.</span>
        </div>

        <div className="approval-actions">
          {isPermission ? (
            <>
              <button className="btn ghost" data-testid="approval-deny" onClick={() => onRespond('deny')}>
                Deny
              </button>
              <span className="spacer" />
              {request.can_remember && (
                <button className="btn secondary" data-testid="approval-always" onClick={() => onRespond('allow_always')}>
                  Always allow
                </button>
              )}
              <button className="btn primary" data-testid="approval-allow" onClick={() => onRespond('allow_once')}>
                Allow once
              </button>
            </>
          ) : (
            <>
              <button className="btn ghost" data-testid="approval-deny" onClick={() => onRespond('deny')}>
                Cancel
              </button>
              <span className="spacer" />
              <button className="btn danger" data-testid="approval-confirm" onClick={() => onRespond('allow_once')}>
                Confirm
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
