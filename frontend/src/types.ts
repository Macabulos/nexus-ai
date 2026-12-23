// Types shared with the NEXUS Rust backend. They mirror the serde shapes in
// desktop/src/commands.rs and core/src/events.rs.

export interface ConversationRecord {
  id: string;
  title: string;
  created_at: string;
  updated_at: string;
  message_count: number;
}

export interface MessageRecord {
  id: number;
  conversation_id: string;
  role: string;
  content: string;
  metadata: string | null;
  created_at: string;
}

export interface PreferenceRecord {
  key: string;
  value: string;
  reason: string | null;
  approved: boolean;
  created_at: string;
  updated_at: string;
}

export interface TaskRunRecord {
  id: string;
  conversation_id: string | null;
  title: string;
  instruction: string;
  status: string;
  plan: string | null;
  summary: string | null;
  error: string | null;
  created_at: string;
  finished_at: string | null;
}

export interface TaskStepRecord {
  id: number;
  task_id: string;
  idx: number;
  tool: string;
  description: string;
  args: string | null;
  status: string;
  verified: boolean | null;
  output: string | null;
  error: string | null;
  attempts: number;
  started_at: string | null;
  finished_at: string | null;
}

export interface TaskDetail {
  run: TaskRunRecord;
  steps: TaskStepRecord[];
}

export interface AppAllowlistRecord {
  app_key: string;
  display_name: string;
  path: string | null;
  added_at: string;
}

export interface AuditRecord {
  id: number;
  ts: string;
  actor: string;
  action: string;
  target: string | null;
  outcome: string;
  detail: string | null;
}

export interface DbStats {
  conversations: number;
  messages: number;
  task_runs: number;
  preferences: number;
  audit_entries: number;
}

export interface AppSettings {
  voice_replies: boolean;
  voice_rate: number;
}

export type PermissionModeName = 'ask' | 'always' | 'denied';

export interface PermissionView {
  key: string;
  title: string;
  description: string;
  risk: string;
  mode: PermissionModeName;
}

export interface PresetView {
  id: string;
  label: string;
  description: string;
  base_url: string;
  default_model: string;
  needs_key: boolean;
  local: boolean;
}

export interface ProviderView {
  preset: string;
  base_url: string;
  model: string;
  resolved_base_url: string;
  resolved_model: string;
  api_key_masked: string;
  has_key: boolean;
  json_mode: boolean;
  timeout_secs: number;
  active_name: string | null;
  active_local: boolean | null;
  offline: boolean;
  error: string | null;
  presets: PresetView[];
}

export interface ProviderTestView {
  ok: boolean;
  message: string;
  latency_ms: number;
  model: string | null;
}

export interface ProviderInput {
  preset: string;
  base_url: string;
  model: string;
  api_key?: string | null;
  clear_key: boolean;
  json_mode: boolean;
  timeout_secs: number;
}

export interface BrowserStatus {
  active: boolean;
  browser: string | null;
  launched: boolean;
  port: number | null;
  url: string | null;
  title: string | null;
}

export interface VoiceView {
  listening: boolean;
  speaking: boolean;
}

/** The optional better speech recognition. `percent` is set while it downloads. */
export interface VoiceSetup {
  installed: boolean;
  percent: number | null;
  error: string | null;
}

export interface EmergencyView {
  active: boolean;
  reason: string | null;
}

export interface PathsView {
  desktop: string;
  documents: string;
  downloads: string;
  home: string;
  workspace: string;
  data_dir: string;
  screenshots_dir: string;
  exports_dir: string;
}

export interface DomainPolicyView {
  restricted: boolean;
  domains: string[];
}

export interface PolicyView {
  allowed_roots: string[];
  emergency: EmergencyView;
  domain: DomainPolicyView;
  tools: string[];
}

export interface Bootstrap {
  app_name: string;
  app_version: string;
  description: string;
  dpi: string;
  data_dir: string;
  db_path: string;
  conversations: ConversationRecord[];
  provider: ProviderView;
  permissions: PermissionView[];
  app_allowlist: AppAllowlistRecord[];
  domain_allowlist: string[];
  domain_restricted: boolean;
  preferences: PreferenceRecord[];
  app_settings: AppSettings;
  emergency: EmergencyView;
  voice: VoiceView;
  browser: BrowserStatus;
  ocr_available: boolean;
  recent_tasks: TaskRunRecord[];
  audit: AuditRecord[];
  stats: DbStats;
  paths: PathsView;
  tools: string[];
}

export interface SendResult {
  conversation_id: string;
  turn_id: string;
  task_id: string | null;
  status: string;
  reply: string;
  verified: boolean | null;
  steps_ok: number;
  steps_failed: number;
}

// ---- Agent events ----------------------------------------------------------

export interface PlanStep {
  tool: string;
  args: Record<string, unknown>;
  description: string;
}

export interface ApprovalRequest {
  id: string;
  kind: 'permission' | 'confirmation';
  permission: string | null;
  title: string;
  detail: string;
  tool: string | null;
  args_preview: string | null;
  can_remember: boolean;
  created_at: string;
}

export type ApprovalDecision = 'allow_once' | 'allow_always' | 'deny' | 'timeout';

export type AgentEvent =
  | { type: 'turn_started'; turn_id: string; conversation_id: string; instruction: string }
  | { type: 'status'; phase: string; message: string }
  | {
      type: 'plan_created';
      task_id: string;
      goal: string;
      steps: PlanStep[];
      source: string;
      notes: string[];
      reply: string | null;
    }
  | {
      type: 'step_updated';
      task_id: string;
      index: number;
      step: PlanStep;
      status: string;
      summary: string | null;
      error: string | null;
      verified: boolean | null;
      attempts: number;
    }
  | { type: 'approval_requested'; request: ApprovalRequest }
  | { type: 'approval_resolved'; id: string; decision: string }
  | {
      type: 'assistant_message';
      turn_id: string;
      conversation_id: string;
      message_id: number;
      content: string;
      task_id: string | null;
      status: string;
      verified: boolean | null;
    }
  | {
      type: 'task_finished';
      task_id: string;
      conversation_id: string;
      status: string;
      summary: string;
      verified: boolean | null;
      steps_ok: number;
      steps_failed: number;
    }
  | {
      type: 'screenshot';
      task_id: string | null;
      source: string;
      data_url: string;
      width: number;
      height: number;
      saved_path: string | null;
    }
  | { type: 'voice_state'; state: 'idle' | 'listening' | 'speaking' }
  | { type: 'transcript'; text: string; final: boolean }
  | { type: 'audit'; action: string; target: string | null; outcome: string; detail: string | null }
  | { type: 'emergency_stop'; active: boolean; reason: string | null }
  | { type: 'info'; message: string }
  | { type: 'error'; message: string };

// ---- UI-only types ---------------------------------------------------------

export type ViewId = 'chat' | 'history' | 'memory' | 'security' | 'settings';

export interface StepView {
  index: number;
  step: PlanStep;
  status: 'pending' | 'running' | 'completed' | 'failed' | 'denied' | 'cancelled' | 'skipped';
  summary: string | null;
  error: string | null;
  verified: boolean | null;
  attempts: number;
}

export interface ActivityState {
  active: boolean;
  taskId: string | null;
  goal: string;
  source: string;
  steps: StepView[];
  notes: string[];
  status: string;
  summary: string;
  verified: boolean | null;
}

export interface ScreenshotView {
  taskId: string | null;
  source: string;
  dataUrl: string;
  width: number;
  height: number;
  savedPath: string | null;
}

export type ToastKind = 'info' | 'error' | 'success';

export interface ToastItem {
  id: number;
  kind: ToastKind;
  message: string;
}
