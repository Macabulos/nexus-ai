# Architecture

NEXUS is a Cargo workspace of focused crates plus a React/TypeScript frontend that runs inside a
Tauri v2 WebView2 window. The AI layer is completely separate from computer control: the task
engine asks for a plan, then executes every step through a permission gate and the same tool
registry whether the plan came from the offline planner or from a language model.

## Crates

| Crate | Package | Responsibility |
| --- | --- | --- |
| `database` | `nexus-database` | SQLite (§schema) via `rusqlite` (bundled SQLite). Connections, migrations, typed records for settings, conversations, messages, preferences, task runs/steps, permissions, allowlists and audit log. |
| `security` | `nexus-security` | The 12 permissions and their modes, `SecurityManager` gate, path sandbox (`PathRoots`, `validate_read/write/delete`), URL sanitising, process launch validation, app allowlist seeding, browser domain allowlist, emergency-stop flag, audit writer. |
| `memory` | `nexus-memory` | Conversation/message bookkeeping, preference notes, task history queries, context bundle for the model, JSON export, selective wipe, database statistics. |
| `core` | `nexus-core` | Provider-independent types (`ChatMessage`, `AiProvider`, `ToolSpec`), the `Tool` trait and `ToolRegistry`, approval types/handlers (`AutoApprove`, `AutoDeny`, `ScriptedApprover`), the event bus (`AgentEvent`, `EventBus`), the task engine, the offline planner, prompts and the result report. |
| `ai` | `nexus-ai` | Provider presets and `ProviderSettings`, `build_provider`, the Claude (Anthropic Messages API) provider, and the OpenAI-compatible HTTP client (`/chat/completions`, JSON mode with automatic retry without it, readable errors, masked keys). |
| `computer` | `nexus-computer` | Low-level Win32 input/output: `SendInput` keyboard and mouse, Unicode typing with pacing, key combos, virtual-screen coordinates, screen capture, clipboard, window enumeration/focus/actions, notification helper. |
| `windows` | `nexus-windows` | Windows integration used by tools: app resolver and allowlisted launch, file helpers, process list, system information, tray notification, shell open. |
| `vision` | `nexus-vision` | Vision service: UI Automation search/click/set-text/focused value, OCR through Windows `Windows.Media.Ocr`, screen-difference change detection, screenshot + OCR. |
| `browser` | `nexus-browser` | `BrowserManager`: launches Chrome or Edge with a dedicated profile and DevTools port, CDP client over WebSocket, page navigation, text/links, click, type with verification, keys, wait, screenshot, status, close; DuckDuckGo Lite search helper. |
| `voice` | `nexus-voice` | `VoiceService`: interruptible text-to-speech and continuous speech recognition through Windows `System.Speech` using hidden PowerShell helper scripts. Emits voice state, transcripts, info and error events. |
| `automation` | `nexus-automation` | The 40 concrete tools and `build_registry(vision, browser)`. Each tool declares its permission, optional confirmation and argument schema. |
| `desktop` | `nexus-desktop` (bin `nexus`) | Tauri v2 application: state, 45 commands, UI approval handler, global emergency hotkey, window lifecycle, graceful shutdown. |
| `tests` | `nexus-tests` | Live integration tests (engine pipeline, files, screenshot, emergency stop, clipboard, OCR, Notepad UI Automation). |
| frontend | — | React 18 + TypeScript + Vite single-page UI embedded into the binary via `frontend/dist`. |

Dependency direction is strictly downward: `desktop → automation, ai, core, voice, browser, vision,
memory, security, database`; tools depend on `core` traits and on OS crates; `core` depends only on
`security` and `memory` traits/records, never on `ai` or on `automation`.

## Task pipeline

`TaskEngine::run_turn` in `core/src/engine.rs` serialises turns with an async lock and runs:

1. **Normalise** the instruction, persist the user message, emit `TurnStarted`, refuse to run while
   an emergency stop is active.
2. **Plan** — emit `Status{phase:"planning"}`. With an AI provider configured, prompt the model
   with the tool catalogue and conversation context and parse `{goal, steps, reply}` JSON (invalid
   steps are dropped). If the model fails or returns nothing usable, fall back to the offline
   planner. In offline mode, `plan_offline` splits clauses at action boundaries and matches known
   command patterns into `PlanStep{tool, args, description}`.
3. **Approve plan** — emit `PlanCreated` (the UI shows the steps and the task title).
4. **Execute each step** in order:
   - Check the emergency/cancel flags.
   - Look up the tool, resolve its `Permission`, and apply the security gate:
     `Allowed` → run; `NeedsApproval` → ask the approval handler (`Permission` dialog with
     Allow once / Always allow / Deny); `Blocked` → mark the step blocked and audit it.
   - If the tool declares a final confirmation (delete, close window, save preference, browser
     submit, launch of a non-allowlisted path…), ask the approval handler again with a
     `Confirmation` dialog. Any "no" ends the step as denied.
   - Execute with `tokio::select!` against the cancellation token and a per-step timeout. Retry
     retryable failures with linear back-off up to `max_retries`.
   - Record status (`completed`, `failed`, `denied`, `blocked`, `cancelled`, `timeout`), tool
     summary, error and the tool's `verified` flag; emit `StepUpdated`; audit each outcome.
   - A screenshot outcome carries an image preview: the engine saves a PNG into
     `screenshots/` and emits `Screenshot` with a data URL.
5. **Recover** — while steps fail and `replans < max_replans`, emit `Status{phase:"recovering"}` and
   ask the provider for a corrective plan for the remaining goal (offline mode has no recovery
   plans; it reports instead).
6. **Report** — compose the reply from the executed steps (`core/src/report.rs`):
   `Done. N of N steps succeeded and all were verified.` only when every step both succeeded and was
   verified; otherwise the report states how many were verified and how many were not confirmed,
   or what failed/was denied/was stopped. Emit `TaskFinished`, store the task run with steps, store
   the assistant message, emit `AssistantMessage` and `Status{phase:"idle"}`.
7. **Speak** (desktop only) — if "Speak replies aloud" is on, the reply is spoken asynchronously.

### Verification contract

A `ToolOutcome` has `ok` and `verified`. `verified = true` is only set when the tool performed an
independent check after acting: saving a file and reading it back, checking a window disappeared,
confirming typed text in the focused control, checking the page title or body text, validating a
screenshot PNG, and so on. Tools that cannot verify (for example a key press) return
`ToolOutcome::success` and the report says "N not confirmed" rather than claiming success.

## Events and the desktop shell

The engine communicates through `EventBus` (a `tokio::sync::broadcast`). `AgentEvent` variants:

`TurnStarted`, `Status`, `PlanCreated`, `StepUpdated`, `ApprovalRequested`, `ApprovalResolved`,
`AssistantMessage`, `TaskFinished`, `Screenshot`, `VoiceState`, `Transcript`, `Audit`,
`EmergencyStop`, `Info`, `Error`.

`desktop/src/main.rs` subscribes once and forwards every event on the Tauri channel
`nexus://event`; the React app reduces them into chat messages, activity steps, approvals, toasts
and the emergency banner. The frontend never talks to the engine directly; it calls typed Tauri
commands defined in `desktop/src/commands.rs` (44 + `memory_stats`).

Notable commands: `bootstrap`, `send_message`, `cancel_task`, `emergency_stop`,
`clear_emergency_stop`, `respond_approval`, conversation CRUD, `list_tasks`, `task_detail`,
`list_audit`, permissions/allowlist/domain management, `get_provider_config`, `save_provider`,
`test_provider`, `get_app_settings`, `save_app_settings`, memory preferences/export/wipes,
`memory_stats`, `voice_test`, `voice_status`, `browser_status`, `browser_close`, window controls
(`window_minimize`, `window_toggle_maximize`, `window_close`), `open_data_folder`, `get_policy`.

### Approvals in the UI

`UiApprovalHandler` (`desktop/src/approvals.rs`) emits `ApprovalRequested`, stores a
`oneshot::Sender` keyed by request id, and waits with a timeout on either the user's decision or
cancellation (Stop button, emergency stop, task cancel). `respond_approval` resolves it. "Always
allow" calls `SecurityManager::grant_always`, which persists the permission as `always`. Pending
dialogs are cancelled on emergency stop and on app shutdown.

### Emergency stop

The STOP button and the global hotkey **Ctrl+Alt+Shift+X** (`desktop/src/hotkey.rs`, raw
`RegisterHotKey` on a dedicated thread) both call `AppState::trigger_emergency_stop`: cancel the
running task token, cancel all pending approvals, stop speech/listening, set the security
emergency flag and emit `EmergencyStop`. While set, the engine refuses new turns, tools refuse to
run, the UI shows a banner and the composer is locked until **Resume** clears the flag.

### Window lifecycle

The window is frameless (`decorations: false`); the React title bar provides drag, minimise,
maximise and close. On `RunEvent::ExitRequested` the app prevents the default exit briefly to close
the NEXUS browser that it launched (so no orphan Chrome/Edge process with the NEXUS profile stays
behind), then exits with code 0. The data folder is removed only by tests, never by the app.

## Data model

`database/src/lib.rs` creates these tables (WAL mode, foreign keys on):

| Table | Purpose |
| --- | --- |
| `settings` | Key/value store: `app.settings` (voice preferences), `provider` (AI provider config JSON), browser allowlist flag, allowlist seed marker |
| `conversations`, `messages` | Chat history with roles and optional task link |
| `preferences` | Approved notes the agent remembers (key, value, reason, timestamps) |
| `task_runs`, `task_steps` | Every executed task with plan, status, summary and per-step tool, args, status, verified flag, attempt count |
| `permissions` | Permission key → mode (`ask`/`always`/`denied`) |
| `app_allowlist` | App key → display name and optional executable path |
| `domain_allowlist` | Domains allowed when the browser allowlist-only policy is on |
| `audit_log` | Timestamp, actor, action, target, outcome, detail for approvals, tool calls, task outcomes, permission changes, allowlist changes, emergency stop |

## Frontend

`frontend/src/App.tsx` holds application state (bootstrap data, conversations, messages, plan and
steps, screenshot, approval, emergency, toasts, view). Events from `api.onEvent` update state
incrementally; on boot, `bootstrap` reloads everything from the database so a restart restores
conversations, history, memory, security settings and the saved provider.

Components: `TitleBar`, `BootScreen`, `ChatView` (hero, suggestions, messages, composer, mic,
emergency banner), `ActivityPanel` (live steps, result, screenshot preview), `ApprovalModal`,
`HistoryView`, `MemoryView`, `SecurityView`, `SettingsView`. Styling is hand-written CSS
(`styles.css`) with a dark mint/cyan/indigo theme. Icons are inline SVG. `api.ts` wraps all Tauri
`invoke` calls and the event listener; `types.ts` mirrors the Rust serialisable types.

## Design choices

- **Provider independence** — the engine knows only `AiProvider`/`ToolSpec`; the offline planner
  and any model produce the same `TaskPlan` shape, and every plan passes the same safety gate.
- **No hidden behaviour** — tools never call the network except the browser tools, `open_url`,
  notifications? (no), and the AI provider. Nothing runs on a timer or in the background except
  the hotkey message loop and the event forwarder.
- **Fail safe by default** — every permission starts as `Ask`; deleting, closing windows, saving
  preferences and submitting browser forms always ask again regardless of permission mode.
- **Local-first** — SQLite, file export, settings and memory never leave the PC unless the user
  configures a remote AI provider or asks the agent to visit a URL.
