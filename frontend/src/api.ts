// Typed wrappers around the Tauri commands and the event channel.

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  AgentEvent,
  AppAllowlistRecord,
  AppSettings,
  ApprovalDecision,
  AuditRecord,
  Bootstrap,
  BrowserStatus,
  ConversationRecord,
  DbStats,
  DomainPolicyView,
  EmergencyView,
  MessageRecord,
  PermissionView,
  PolicyView,
  PreferenceRecord,
  ProviderInput,
  ProviderTestView,
  ProviderView,
  SendResult,
  TaskDetail,
  TaskRunRecord,
  VoiceSetup,
  VoiceView,
} from './types';

export const EVENT_CHANNEL = 'nexus://event';

export function listenEvents(handler: (event: AgentEvent) => void): Promise<UnlistenFn> {
  return listen<AgentEvent>(EVENT_CHANNEL, (event) => handler(event.payload));
}

/** Ctrl+Shift+Space was pressed. */
export function listenBar(handler: () => void): Promise<UnlistenFn> {
  return listen('nexus://bar', handler);
}

export const api = {
  // Startup and chat
  bootstrap: () => invoke<Bootstrap>('app_bootstrap'),
  sendMessage: (conversationId: string, text: string) =>
    invoke<SendResult>('send_message', { conversationId, text }),
  cancelTask: () => invoke<boolean>('cancel_task'),
  emergencyStop: (reason?: string) => invoke<EmergencyView>('emergency_stop', { reason: reason ?? null }),
  clearEmergencyStop: () => invoke<EmergencyView>('clear_emergency_stop'),
  respondApproval: (id: string, decision: ApprovalDecision) =>
    invoke<boolean>('respond_approval', { id, decision }),

  // Conversations and history
  listConversations: () => invoke<ConversationRecord[]>('list_conversations'),
  getMessages: (conversationId: string, limit?: number) =>
    invoke<MessageRecord[]>('get_messages', { conversationId, limit: limit ?? null }),
  createConversation: () => invoke<ConversationRecord>('create_conversation'),
  renameConversation: (id: string, title: string) => invoke<void>('rename_conversation', { id, title }),
  deleteConversation: (id: string) => invoke<boolean>('delete_conversation', { id }),
  listTasks: (limit?: number) => invoke<TaskRunRecord[]>('list_tasks', { limit: limit ?? null }),
  getTaskDetail: (id: string) => invoke<TaskDetail | null>('get_task_detail', { id }),
  listAudit: (limit?: number) => invoke<AuditRecord[]>('list_audit', { limit: limit ?? null }),

  // Security
  getPermissions: () => invoke<PermissionView[]>('get_permissions'),
  setPermission: (key: string, mode: string) => invoke<PermissionView[]>('set_permission', { key, mode }),
  addAppAllowlist: (app: string) => invoke<AppAllowlistRecord[]>('add_app_allowlist', { app }),
  removeAppAllowlist: (key: string) => invoke<AppAllowlistRecord[]>('remove_app_allowlist', { key }),
  setDomainPolicy: (restricted: boolean) => invoke<DomainPolicyView>('set_domain_policy', { restricted }),
  addDomain: (domain: string) => invoke<DomainPolicyView>('add_domain', { domain }),
  removeDomain: (domain: string) => invoke<DomainPolicyView>('remove_domain', { domain }),
  getPolicy: () => invoke<PolicyView>('get_policy'),

  // AI provider
  getProviderConfig: () => invoke<ProviderView>('get_provider_config'),
  saveProviderConfig: (input: ProviderInput) => invoke<ProviderView>('save_provider_config', { input }),
  testProvider: () => invoke<ProviderTestView>('test_provider'),

  // Settings and voice
  getAppSettings: () => invoke<AppSettings>('get_app_settings'),
  saveAppSettings: (settings: AppSettings) => invoke<AppSettings>('save_app_settings', { settings }),
  voiceStatus: () => invoke<VoiceView>('voice_status'),
  voiceSetupStatus: () => invoke<VoiceSetup>('voice_setup_status'),
  installVoice: () => invoke<VoiceSetup>('install_voice'),
  startListening: () => invoke<boolean>('start_listening'),
  stopListening: () => invoke<void>('stop_listening'),
  testVoice: () => invoke<void>('test_voice'),
  stopSpeaking: () => invoke<void>('stop_speaking'),

  // Memory
  listPreferences: () => invoke<PreferenceRecord[]>('list_preferences'),
  savePreference: (key: string, value: string) => invoke<PreferenceRecord[]>('save_preference', { key, value }),
  deletePreference: (key: string) => invoke<boolean>('delete_preference', { key }),
  exportMemory: () => invoke<string>('export_memory'),
  wipeMemory: () => invoke<DbStats>('wipe_memory'),
  wipeAll: () => invoke<DbStats>('wipe_all'),
  memoryStats: () => invoke<DbStats>('memory_stats'),

  // Browser and window
  browserStatus: () => invoke<BrowserStatus>('browser_status'),
  closeBrowser: () => invoke<BrowserStatus>('close_browser'),
  windowMinimize: () => invoke<void>('window_minimize'),
  windowToggleMaximize: () => invoke<boolean>('window_toggle_maximize'),
  windowClose: () => invoke<void>('window_close'),
  windowBar: (height: number | null, focus: boolean) => invoke<void>('window_bar', { height, focus }),
  openDataFolder: () => invoke<void>('open_data_folder'),
};

export function errorText(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err instanceof Error) return err.message;
  if (err && typeof err === 'object' && 'message' in err) return String((err as { message: unknown }).message);
  return String(err);
}
