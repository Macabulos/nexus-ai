# Security

NEXUS is designed so that the user stays in control of every sensitive action, every action is
auditable, and nothing happens silently. This document describes the controls that exist in the
code and how they fit together.

## Permission model

Every tool declares exactly one `Permission`. Before a tool runs, the engine asks
`SecurityManager::check(permission)`:

| Permission key | Title | Risk | Covers |
| --- | --- | --- | --- |
| `screen_capture` | View your screen | medium | Screenshots, finding controls, reading text on screen, waiting for screen changes |
| `input_control` | Control apps and read app controls | high | Mouse click/scroll, typing, key presses, clicking/filling UI Automation elements |
| `app_control` | Open, focus and close apps | high | Launch allowlisted apps, focus/minimise/maximise/restore/close windows, open folders/URLs |
| `system_info` | Read system and window info | low | Window list, process list, system information, `wait`, clipboard-independent queries |
| `clipboard` | Read and change the clipboard | medium | Copy text to the clipboard, read it back |
| `file_read` | Read files | medium | List folders, read text files, search file names |
| `file_write` | Create and change files | high | Create folders, write text files, save downloads |
| `file_delete` | Delete files | high | Delete files and folders (always asks a second confirmation) |
| `browser_control` | Control the browser | high | Open sites, search, read pages, links, click, fill forms, press keys, screenshots, close browser |
| `notifications` | Show notifications | low | Windows notifications |
| `memory_write` | Remember preferences | low | Save notes and recall preferences |
| `voice` | Use the microphone and speakers | medium | Speech recognition while the microphone is switched on (off at every start), optional voice fingerprint (`voice/my-voice.txt`, deleted by "Forget" and "Wipe all"), spoken replies |

Each permission has one of three modes, stored in the `permissions` table and shown in
**Security → Permissions**:

- **Ask** (default for every permission) — a dialog appears before each use. The dialog explains
  what NEXUS wants to do and offers **Allow once**, **Always allow** and **Deny**.
- **Allow** — the permission is granted without asking (set by pressing "Always allow" in a
  dialog or choosing Allow in the Security page).
- **Deny** — the capability is blocked completely; the step fails with an explanation and the
  attempt is audited as `tool.blocked`.

The engine re-reads the mode from the database on every check, so changing a mode in the Security
page takes effect immediately, including while a conversation is open.

## Confirmations that always ask again

Independent of the permission mode, these tools declare a final `ConfirmRequest` and the engine
always shows a confirmation dialog before running them:

- `delete_path` — "Delete this file or folder?" with the resolved absolute path and item type.
- `window_action` with `action = "close"` — closing an app window.
- `remember` — saving a preference or note.
- `browser_download` — saving a file from the web.
- `browser_type` when the action looks like a submit (Enter key or a submit control).
- `launch_app` when explicitly launched outside the built-in list (custom .exe path).

A denial at either stage stops the step (`denied`), records it, and is reported to the user as
"You denied this permission, so the step did not run." No retry is attempted.

## App allowlist

- A built-in allowlist is seeded on first run: Chrome, Microsoft Edge, Firefox, Brave, Notepad,
  Calculator, Paint, File Explorer, Settings, Visual Studio Code, Word, Excel, PowerPoint,
  Outlook, Snipping Tool (keys are normalised identifiers like `notepad`, `chrome`).
- `launch_app` only starts apps whose resolved key is on the allowlist; anything else is refused
  with "… is not on the app allowlist. Add it in Security > App allowlist first."
- The Security page lists the allowlist, lets the user add an app by name or executable path, and
  remove entries. Changes are stored in `app_allowlist` and audited.
- `resolve_app` validates that a custom path is an existing `.exe` and rejects risky arguments
  (`validate_process_launch`).
- The Windows key is rejected in `press_keys` combinations.

## File sandbox

`PathRoots` defines the folders NEXUS may touch (all under the current user):

- Write: `{workspace}` (inside NEXUS data), `Desktop`, `Documents`, `Downloads`.
- Read: the write roots plus `Pictures`, `Videos`, `Music`.
- Delete: files and folders inside the write roots; deleting a root itself or anything outside is
  refused.

Paths are expanded from planner tokens (`{desktop}`, `{documents}`, `{downloads}`, `{workspace}`,
`{home}`, `~`) and then validated after canonicalisation: the longest existing ancestor is
resolved and checked against the allowed roots, so `..` traversal and symlinks/junctions that
point outside are rejected. Windows protected locations (`C:\Windows`, Program Files, startup
folders) are never in the allowed roots.

## Browser controls

- NEXUS starts its own Chrome or Edge with a separate profile directory
  (`browser-profile/<kind>-profile`) under the data folder; it never attaches to the user's
  everyday browser session.
- Only `http://` and `https://` URLs are accepted; `sanitize_url` rejects `file:`, `javascript:`,
  `data:` and other schemes.
- **Allowlist only** mode (Security → Browser access, off by default): when on, `browser_open`
  and `browser_search` refuse any site whose host is not in the domain allowlist. Domains can be
  added/removed in the Security page.
- `browser_download` needs the `file_write` permission, is blocked when `browser_control` is denied,
  checks the domain allowlist on every redirect, never replaces a file, refuses executable types and
  marks the file as coming from the internet (Windows).
- Submitting forms asks for confirmation. Typing verifies the field contains the text afterwards.
- NEXUS closes the browser it launched when the app exits or when the user presses "Close NEXUS
  browser".

## AI provider and key handling

- The AI layer never executes anything itself; a model can only propose steps in the plan format,
  and every step still passes the permission gate and confirmations above.
- API keys are stored only in the local SQLite `settings` row (`provider`) with the rest of the
  provider configuration. They are never shown again in the UI (only a masked hint), never logged
  and never included in memory exports.
- Connection errors are shown to the user in plain language; the key is not echoed.
- The default mode is the **Offline planner**: no model is used and nothing leaves the PC.

## Audit log

`SecurityManager::audit(actor, action, target, outcome, detail)` writes to `audit_log`. Audited
events include:

- `approval.responded` (allow once / always / deny / timeout)
- `tool.execute` with outcome `ok`, `failed`, `denied`, `blocked`, `cancelled`, `timeout`
- `permission.changed`, `allowlist.app.added/removed`, `allowlist.domain.added/removed`
- `task.started` / `task.finished`
- `emergency_stop.triggered` and `emergency_stop.cleared`

The latest 200 entries are shown in **Security → Audit log** with time, actor, action, target and
outcome. The log is local; "Delete everything" in Memory removes it after a typed confirmation.

## Emergency stop and cancellation

- Red STOP button in the left rail, always visible; locks the composer and shows an emergency
  banner with **Resume**.
- Global hotkey **Ctrl+Alt+Shift+X** works even when the window is in the background (registered
  with Win32 `RegisterHotKey`; if another app owns the combination NEXUS reports it and the STOP
  button still works).
- Pressing STOP cancels the running task's token, denies all pending approval dialogs, stops
  speech and microphone listening, and raises the emergency flag. Waiting and retry loops abort
  promptly; tools check the flag before and during long operations.
- While the flag is set, new instructions and tool actions are refused with "Emergency stop is
  active. Press Resume before you send a new request." Resume clears the flag; nothing runs
  automatically afterwards.
- A normal Cancel (while a task runs) cancels only the current turn.

## Limits and retries

- Maximum 24 steps per plan, 2 recovery plans, 90-second step timeout (45 s in tests), 2 retries
  per retryable step with back-off, 4000-character typing limit, 120-second maximum wait,
  page-read truncation at 12 000 characters.
- Failures are never retried when the tool marks them non-retryable (permission denied, invalid
  arguments, app not allowlisted, unsupported action).

## What NEXUS never does

- No hidden monitoring, keylogging, recording, or background collection.
- No input or keystrokes when no task is running (the hotkey thread only listens for Ctrl+Alt+Shift+X).
- No persistence of the microphone stream: recognition stops after a single utterance or the
  configured timeout.
- No silent file deletion: every delete shows a confirmation with the absolute path.
- No automatic launch at startup (no Run-key entry, no service, no scheduled task).

## Reporting a security issue

This is a local desktop project without a hosted service; report problems through the project's
issue tracker. Please do not include real API keys or personal files in reports.
