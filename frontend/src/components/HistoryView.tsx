import { useEffect, useState } from 'react';
import { Icon } from '../icons';
import { api, errorText } from '../api';
import { formatDateTime, prettyJson, relativeTime, statusText, truncate } from '../format';
import type { TaskDetail, TaskRunRecord, ToastKind } from '../types';

interface Props {
  tasks: TaskRunRecord[];
  loading: boolean;
  onRefresh: () => void;
  notify: (kind: ToastKind, message: string) => void;
}

const FILTERS: { id: string; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'completed', label: 'Completed' },
  { id: 'partial', label: 'Partly done' },
  { id: 'failed', label: 'Failed' },
  { id: 'cancelled', label: 'Stopped' },
];

function statusTone(status: string): string {
  if (status === 'completed') return 'ok';
  if (status === 'partial') return 'warn';
  if (status === 'failed') return 'bad';
  if (status === 'cancelled') return 'muted';
  if (status === 'running') return 'accent';
  return 'muted';
}

function stepTone(status: string): string {
  if (status === 'completed') return 'ok';
  if (status === 'failed' || status === 'denied') return 'bad';
  if (status === 'running') return 'accent';
  if (status === 'cancelled') return 'muted';
  return 'muted';
}

export default function HistoryView({ tasks, loading, onRefresh, notify }: Props) {
  const [filter, setFilter] = useState('all');
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<TaskDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);

  useEffect(() => {
    if (selectedId && !tasks.some((t) => t.id === selectedId)) setSelectedId(null);
    if (!selectedId && tasks.length > 0) setSelectedId(tasks[0].id);
  }, [tasks, selectedId]);

  useEffect(() => {
    if (!selectedId) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setDetailLoading(true);
    api
      .getTaskDetail(selectedId)
      .then((d) => {
        if (!cancelled) setDetail(d);
      })
      .catch((err) => {
        if (!cancelled) notify('error', errorText(err));
      })
      .finally(() => {
        if (!cancelled) setDetailLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId, tasks, notify]);

  const filtered = filter === 'all' ? tasks : tasks.filter((t) => t.status === filter);

  return (
    <div className="page history-page">
      <div className="page-head">
        <div>
          <h1>Execution history</h1>
          <p>Every task NEXUS ran, with each step, its tool, the output and whether it was verified.</p>
        </div>
        <button className="btn secondary" onClick={onRefresh} disabled={loading}>
          <Icon name="refresh" size={15} /> {loading ? 'Refreshing…' : 'Refresh'}
        </button>
      </div>

      <div className="filter-row">
        {FILTERS.map((f) => {
          const count = f.id === 'all' ? tasks.length : tasks.filter((t) => t.status === f.id).length;
          return (
            <button key={f.id} className={`filter-chip ${filter === f.id ? 'is-active' : ''}`} onClick={() => setFilter(f.id)}>
              {f.label} <span className="count">{count}</span>
            </button>
          );
        })}
      </div>

      <div className="history-grid">
        <div className="card list-card">
          {filtered.length === 0 && (
            <div className="empty-block">
              <Icon name="history" size={26} />
              <strong>No tasks here yet</strong>
              <span>Run an instruction from the chat and it will appear in this list.</span>
            </div>
          )}
          {filtered.map((task) => (
            <button
              key={task.id}
              className={`task-row ${task.id === selectedId ? 'is-active' : ''}`}
              onClick={() => setSelectedId(task.id)}
              data-testid="task-row"
            >
              <div className="task-row-top">
                <span className={`pill pill-${statusTone(task.status)}`}>{statusText(task.status)}</span>
                <span className="task-row-time">{relativeTime(task.created_at)}</span>
              </div>
              <div className="task-row-title">{truncate(task.instruction, 110)}</div>
              {task.summary && <div className="task-row-summary">{truncate(task.summary.split('\n')[0], 120)}</div>}
            </button>
          ))}
        </div>

        <div className="card detail-card" data-testid="task-detail">
          {!detail && !detailLoading && (
            <div className="empty-block">
              <Icon name="activity" size={26} />
              <strong>Select a task</strong>
              <span>Its plan, steps and results will show here.</span>
            </div>
          )}
          {detailLoading && !detail && (
            <div className="empty-block">
              <span className="spinner" />
              <span>Loading task…</span>
            </div>
          )}
          {detail && (
            <>
              <div className="detail-head">
                <div className="detail-tags">
                  <span className={`pill pill-${statusTone(detail.run.status)}`}>{statusText(detail.run.status)}</span>
                  <span className="detail-time">{formatDateTime(detail.run.created_at)}</span>
                </div>
                <h2>{detail.run.instruction}</h2>
                {detail.run.error && <div className="inline-error">{detail.run.error}</div>}
              </div>

              {detail.run.summary && (
                <div className="detail-summary">
                  <div className="section-label">Report</div>
                  <pre>{detail.run.summary}</pre>
                </div>
              )}

              <div className="section-label">Steps ({detail.steps.length})</div>
              <ol className="detail-steps">
                {detail.steps.map((step) => (
                  <li key={step.id} className="detail-step">
                    <div className="detail-step-head">
                      <span className="step-num">{step.idx + 1}</span>
                      <span className="detail-step-desc">{step.description}</span>
                      <span className={`pill pill-${stepTone(step.status)}`}>{statusText(step.status)}</span>
                      {step.status === 'completed' && (
                        <span className={`pill ${step.verified ? 'pill-ok' : 'pill-warn'}`}>
                          {step.verified ? 'verified' : 'not confirmed'}
                        </span>
                      )}
                      {step.attempts > 1 && <span className="pill pill-muted">{step.attempts} attempts</span>}
                    </div>
                    <div className="detail-step-meta">
                      <code>{step.tool}</code>
                      {step.args && step.args !== '{}' && <code className="args">{truncate(step.args, 220)}</code>}
                    </div>
                    {step.output && (
                      <div className="detail-step-output">
                        <span className="label">Output</span>
                        <pre>{step.output}</pre>
                      </div>
                    )}
                    {step.error && (
                      <div className="detail-step-error">
                        <span className="label">Error</span>
                        <pre>{step.error}</pre>
                      </div>
                    )}
                    {step.args && step.args !== '{}' && (
                      <details className="detail-step-args">
                        <summary>Arguments</summary>
                        <pre>{prettyJson(step.args)}</pre>
                      </details>
                    )}
                  </li>
                ))}
              </ol>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
