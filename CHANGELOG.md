# Changelog

All notable changes to NEXUS are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses semantic versioning.

## [Unreleased]

### Added

- **Settings → Voice → Download better voice** installs the better speech recognition with one click and shows
  the progress. It replaces `scripts/setup-voice.ps1`.
- Take over at any time: when the user moves the mouse or types in another app, NEXUS waits before it clicks,
  types or scrolls, and continues after a pause of 1.5 seconds (Windows).
- `draw_on_screen` tool: circles, boxes, arrows and text above all windows, for example "circle the Save
  button". A ring shows where NEXUS clicks (Windows).
- Small bar above the other apps (Ctrl+Shift+Space): type or speak while you work in another app. A new
  instruction replaces the running task, and Esc twice within a second (or saying "stop") stops it.
- Email by voice or text: "message John in email saying …" opens a filled-in Gmail message in the
  default browser. NEXUS never sends it.
- Offline Whisper speech recognition for the microphone, which also ignores sounds without a human
  voice. Near misses such as "open wave" become the closest known command.
- Small local Qwen3 0.6B model that NEXUS starts itself (`scripts/setup-qwen.ps1`): it answers
  questions while the offline planner runs commands.
- `browser_download` tool and the offline command "download <link> to my desktop".
- Benchmarks for the offline planner, path validation and audit log.

### Fixed

- Searching for a control no longer finds the NEXUS window itself.
- "What is my system info?" is understood without an AI model.
- Links that contain `?` and `&` now open in the default browser.
- A stop just before a step begins is now reported as "Stopped." instead of "The task did not complete."
- Voice is hands-free: click the microphone once and every phrase is recognized until you click it
  again. Before, releasing the button discarded what was said. "Listening" now appears only when the
  microphone is open, NEXUS ignores its own spoken replies, and a silent microphone is reported.
- With the speech models installed, NEXUS records the microphone itself. Before, Windows cut phrases
  in the middle of a word ("open brave" became "open w").
- Browser tools now use Microsoft Edge or Brave when Google Chrome is not installed.
- On Windows, file names such as `run.exe.` or `run.exe::$DATA` no longer get past the executable
  file block.

## [0.1.0] — 2026-12-18

First complete release of NEXUS AI ("Your Personal AI Computer Assistant") for Windows.

### Added

- **Task engine (`nexus-core`)**: plan → permission gate → execute → verify → report pipeline with
  per-step timeouts, retries for retryable failures, bounded recovery plans, cancellation, and a
  report that distinguishes verified, unconfirmed and failed steps. Never reports success for a
  step the tool could not confirm.
- **Offline planner**: built-in command planner for direct commands (screens, windows, apps, files,
  clipboard, browser navigation and page reading, web search, remembering preferences, waiting,
  system information, key presses, typing, clicking, scrolling, opening folders/URLs, notifications)
  with multi-clause splitting ("open notepad, type hello, then close notepad"). Small talk and
  unclear requests get a safe explanation and suggestion, never a guess.
- **Provider-independent AI (`nexus-ai`)**: OpenAI-compatible chat client with JSON tool-call
  parsing and a plain-text fallback; presets for Offline planner, LM Studio, Ollama, llama.cpp,
  OpenAI, OpenRouter, Groq and custom endpoints; connection test with readable error messages;
  keys masked and never exported.
- **Computer control (`nexus-computer`, `nexus-windows`)**: SendInput keyboard/mouse control,
  Unicode typing, key combos (Windows key blocked), foreground unlocking, virtual-screen aware
  pointer positioning, screen capture, clipboard read/write, window enumeration/focus/actions,
  app resolution and allowlisted launch, file helpers, tray notifications.
- **Vision (`nexus-vision`)**: UI Automation element search, click and text setting; focused
  field value; screen-diff change detection; Windows OCR on real screenshots (runs without
  blocking the async runtime).
- **Browser automation (`nexus-browser`)**: launches Chrome or Edge with a separate NEXUS profile
  over the DevTools protocol; open, read text, links, click by text/selector, type with
  verification, press keys, wait, screenshot, status, close; offline DuckDuckGo Lite search; live
  test against a local HTTP server.
- **Files**: list, search, read, write with read-back checks, create folders, delete paths —
  confined to user folders and the NEXUS workspace, with symlink-aware path validation.
- **Voice (`nexus-voice`)**: spoken replies (interruptible) and push-to-talk recognition through
  Windows `System.Speech` via hidden PowerShell helpers — fully offline.
- **Automation registry (`nexus-automation`)**: 39 tools, each declaring permission, optional
  confirmation, argument validation and, where possible, independent verification.
- **Security (`nexus-security`)**: 12 permissions with Ask/Allow/Deny modes, built-in app allowlist
  (15 apps, extensible), optional browser domain allowlist, URL and command validation, emergency
  stop flag, audit log for approvals, tool calls, task outcomes, permission and allowlist changes.
- **Memory and storage (`nexus-memory`, `nexus-database`)**: SQLite (WAL) schema for settings,
  conversations, messages, preferences, task runs/steps, permissions, allowlists and audit log;
  context bundles for the model; JSON export; selective wipe.
- **Desktop app (`nexus-desktop`, `nexus.exe`)**: Tauri v2 shell with 45 commands, a typed event
  stream to the UI, frameless custom window, UI approval handler with "Always allow", global
  emergency-stop hotkey Ctrl+Alt+Shift+X, graceful exit that closes the NEXUS browser.
- **User interface (`frontend/`)**: React 18 + TypeScript + Vite; boot screen; title bar; rail
  navigation (Chat, History, Memory, Security, Settings); chat with history and suggestions; live
  activity panel with per-step status, verification badges, arguments and screenshot previews;
  approval modal; history explorer with filters and step details; memory manager with export and
  wipes; security centre with permission modes, app/domain allowlists and audit table; settings
  for AI engine, voice and browser; toasts; emergency banner with Resume; keyboard and focus
  states.
- **Branding and packaging**: original hexagon-N logo and generated icon set (PNG, ICO),
  installer header and sidebar artwork, NSIS installer (current user, WebView2 bootstrapper).
- **Tests**: 104 Rust unit and live integration tests, 48-check end-to-end UI script that drives
  the real desktop through WebView2 DevTools, and a CDP snapshot helper.
- **Documentation**: README, architecture, security, user guide, development, testing, installer
  documents and this changelog.

### Known limitations

- The NSIS installer is not code-signed (no certificate in this environment); SmartScreen may warn.
- The browser tools launch a visible browser window; the automated live suites use headless or
  the shared E2E browser session.
- Two chat protocols are implemented: the OpenAI-compatible one and Claude's native Messages API.
  Other protocols need an OpenAI-compatible gateway. The Claude, Gemini, Mistral, DeepSeek, xAI and
  Together presets were tested against a local stub server only, not against the live services.
- Speech recognition depends on a dictation grammar installed for the Windows display/speech
  language; the UI reports when none is available.
- Remote AI providers were exercised with unit tests and a reachable local HTTP stub plus a
  live dead-endpoint failure check; no paid provider key was available for a live cloud call.
