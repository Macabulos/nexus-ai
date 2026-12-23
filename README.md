<p align="center">
  <img src="desktop/icons/128x128.png" width="112" alt="NEXUS logo" />
</p>

<h1 align="center">NEXUS AI</h1>
<p align="center"><strong>Your Personal AI Computer Assistant</strong></p>

<p align="center">
  <a href="https://github.com/itsupportgoc-alt/nexus/releases/latest/download/NEXUS-AI_0.1.0_x64-setup.exe"><strong>⬇ Download NEXUS AI for Windows (x64 installer)</strong></a>
</p>

<p align="center">
  <a href="https://github.com/itsupportgoc-alt/nexus/releases/latest/download/NEXUS-AI_0.1.0_amd64.AppImage"><strong>⬇ Download for Linux (AppImage)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/itsupportgoc-alt/nexus/releases/latest/download/NEXUS-AI_0.1.0_amd64.deb"><strong>Linux .deb (Ubuntu / Debian)</strong></a>
</p>

<p align="center">
  <img src="documentation/screenshots/chat-task.png" width="860" alt="NEXUS AI user interface" />
</p>

NEXUS is a Windows desktop AI computer agent. You tell it what to do in plain language, and it
plans the steps, uses the computer to carry them out, checks the result, and reports back. It can
launch and focus apps, type, click, read the screen (UI Automation + Windows OCR), drive a
dedicated Chrome/Edge browser, work with files, speak and listen with the built-in Windows speech
engine, and remember what you approve. It runs entirely on your PC and works offline with a
built-in command planner; you can attach a local model or an online one (Claude, Gemini, OpenAI and more) whenever you
want free-form reasoning.

Every sensitive step asks for your permission first. Everything is written to a local audit log,
and a red STOP button (plus the global hotkey **Ctrl+Alt+Shift+X**) halts the agent immediately.

---

## Highlights

| Area | What NEXUS really does |
| --- | --- |
| **Task engine** | Turns a request into a multi-step plan, executes each step through a permission gate, verifies the result, retries safely, recovers with a second plan when a step fails, and never claims success without verification. |
| **Computer control** | Launch/focus/minimize/maximize/close allowlisted apps, keyboard and Unicode text input, mouse click/scroll, UI Automation element search/click/typing, screen capture, window change detection, clipboard, notifications. |
| **Screen understanding** | UI Automation tree search (buttons, edits, links by name/role/window) and Windows OCR on real screenshots. |
| **Browser automation** | Opens sites in Chrome or Edge with a separate NEXUS profile, reads page text, lists links, clicks by text or CSS selector, types into fields, presses keys, waits for content, takes PNG screenshots, downloads files from direct links (100 MB at most, always asks first), closes the browser it started. Search works offline with DuckDuckGo Lite. |
| **Files** | List, search, read, write (with read-back verification), create folders, delete. All paths are confined to your Desktop, Documents, Downloads, Pictures/Videos/Music (read) and NEXUS workspace. Deletes always need a confirmation. |
| **AI, provider-independent** | Offline command planner by default. Online: Claude (native API), OpenAI, Google Gemini, Mistral, DeepSeek, xAI, Together, OpenRouter, Groq. Local: Qwen3 0.6B started by NEXUS, LM Studio, Ollama, llama.cpp. Plus any custom OpenAI-compatible endpoint. Keys stay in your local database and are never shown again or exported. |
| **Voice** | Hands-free speech recognition (click the microphone once, it listens until you click again) and spoken replies through the Windows `System.Speech` engine — works offline with no extra install. Speech can be interrupted at any time. |
| **Memory** | Local SQLite store for conversations, approved preferences, task history with per-step reports, permissions and audit log. Export to JSON, wipe conversations or everything, with typed confirmation. |
| **Security** | 12 explicit permissions (Ask / Allow / Deny), app allowlist, optional browser domain allowlist, command and URL validation, path sandbox, confirmations for delete/close/remember, full audit trail, emergency stop and resume. |
| **Experience** | Custom frameless desktop UI (React + TypeScript in a Tauri v2 WebView2 shell): chat, live activity panel with step-by-step verification and screen previews, approval dialogs, history explorer, memory manager, security centre, settings, toasts, boot screen and original branding. |

## Screenshots

| Chat with live activity | Browser task |
| --- | --- |
| ![Screenshot task](documentation/screenshots/chat-task.png) | ![Browser task](documentation/screenshots/browser-task.png) |
| **Security centre** | **AI engine settings** |
| ![Security](documentation/screenshots/security.png) | ![Settings](documentation/screenshots/settings-ai-engine.png) |
| **Execution history** | **Memory** |
| ![History](documentation/screenshots/history.png) | ![Memory](documentation/screenshots/memory.png) |

All screenshots are real captures of the running application, taken by the end-to-end UI script
(`scripts/e2e-ui.mjs`) while it drove real tasks on Windows 11.

## Using NEXUS

Offline examples that work with the built-in planner right after installing:

- `Take a screenshot`
- `List open windows`
- `Open notepad, type Hello from NEXUS, then close notepad`
- `Create a folder called Notes on my desktop`
- `Write a file called Notes/todo.txt on my desktop with content Buy milk`
- `Read the file {desktop}/Notes/todo.txt`
- `Delete the file {desktop}/Notes/todo.txt`
- `Download https://example.com/file.pdf to my desktop`
- `Go to example.com and read the page`, `Search the web for Rust tutorials`
- `Remember that I prefer short answers`, `What do you remember?`
- `Message ana@example.com in email saying I will be late` — opens the filled-in message in Gmail in
  your default browser; you press Send
- `Circle the Save button`, `Show me where Settings is`, `Write good morning on the screen`,
  `Clear the drawings`
- `Wait 5 seconds`, `What is my system info?`, `Copy hello to the clipboard`
- `Help` — lists example commands

Press **Ctrl+Shift+Space** for the small bar that stays above your other apps. Type or speak there, give
a new instruction while NEXUS works to replace the running task, and press **Esc** twice to stop it.
Move the mouse or type in another app to take over: NEXUS waits and continues when you pause.

For free-form requests, open **Settings → AI engine**, pick a preset (for example Ollama or
LM Studio on your own machine, or OpenAI/Groq with a key), save, and use **Test connection**.
The task engine, safety gates and tools are identical in both modes.

### Microphone: better speech recognition

With these offline models NEXUS understands accented English much better than Windows does, and it
ignores music, fans, knocks and other sounds without a human voice. It accepts every person, so
speech from a TV still counts. English only. Uses OpenAI's
[Whisper base.en](https://github.com/openai/whisper) (MIT). Commands that it almost got right, such as
"open wave", are matched to the closest known command. Install the models once:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\setup-voice.ps1   # about 170 MB, Windows only
```

### Small local Qwen model

For PCs with little memory (tested with 4 GB, no graphics card). It answers questions offline; your
commands still go to the built-in planner. Expect simple answers, mistakes and 10-20 seconds per reply.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\setup-qwen.ps1   # about 700 MB, Windows only
```

Then choose **Qwen3 0.6B** in **Settings → AI engine**. NEXUS starts the model, and stops it on exit.

## Install

Build produces an NSIS installer (current-user install, no admin rights needed):

```
target/release/bundle/nsis/NEXUS AI_0.1.0_x64-setup.exe
```

The installer is not code-signed, so Windows SmartScreen may ask you to confirm. It installs
`nexus.exe`, shortcuts and an uninstaller, and carries the WebView2 bootstrapper so the app works
on machines without WebView2.

## Linux

NEXUS also runs on Linux (x86-64), built by GitHub Actions (`.github/workflows/linux.yml`).

```bash
# AppImage: no install needed
chmod +x NEXUS-AI_0.1.0_amd64.AppImage && ./NEXUS-AI_0.1.0_amd64.AppImage

# Ubuntu / Debian package
sudo apt install ./NEXUS-AI_0.1.0_amd64.deb
```

What works on Linux: the chat interface, task planner and engine, memory, security and permissions,
AI providers (offline planner or any OpenAI-compatible model), file tools, browser automation
(needs Chrome, Chromium, Brave or Edge installed), launching apps from the allowlist, process list,
system info, and notifications (`notify-send`) / opening folders (`xdg-open`).

Not available on Linux yet (the tools say so instead of failing silently): mouse and keyboard
control, screen capture and OCR, window management, UI Automation, the clipboard tools, voice
input and output, and the global emergency hotkey (the STOP button still works). The Linux build was
compiled and unit-tested on Ubuntu in CI, but the app window itself has not been run on a real
Linux desktop by the author.

## Build from source

Prerequisites on Windows 10/11 x64:

- Rust with the GNU toolchain (`rustup default stable-x86_64-pc-windows-gnu` or `stable-gnu`) and
  MinGW-w64 `gcc` on `PATH` (for example `C:\msys64\mingw64\bin`). No MSVC build tools are needed.
- Node.js 20+ and npm (developed with Node 24 / npm 11).
- WebView2 runtime (preinstalled on Windows 11), Chrome or Edge for browser automation.

```bash
# 1. Frontend assets
npm --prefix frontend install
npm --prefix frontend run build

# 2. Run in development (debug executable with console)
cargo build -p nexus-desktop
./target/debug/nexus.exe

# 3. Release binary + NSIS installer
npm --prefix desktop install
npm --prefix desktop run build
# -> target/release/nexus.exe
# -> target/release/bundle/nsis/NEXUS AI_0.1.0_x64-setup.exe
```

## Testing

```bash
cargo test --workspace -- --test-threads=1   # 104 unit and live integration tests
node scripts/e2e-ui.mjs                      # 48 checks driving the real desktop UI
cargo test --release -p nexus-tests --test benchmarks -- --ignored --nocapture   # timings
```

The live tests and the E2E script use the actual Windows desktop: they capture screenshots, run
OCR, open and close Notepad, create and delete files in a throw-away workspace, drive the NEXUS
browser against a local website and answer the real approval dialogs. Close any running NEXUS
before `scripts/e2e-ui.mjs`, and do not touch the mouse or keyboard while it runs.

## Known limits

- Downloads do not use the browser's sign-in, so files behind a login cannot be downloaded yet.

## Architecture at a glance

```
frontend/ (React + TypeScript)  ⇄  desktop/ (Tauri shell, 45 commands, events)
                                         │
        ┌────────────────────────────────┼──────────────────────────────┐
   core/ (task engine, planner,      automation/ (41 tools)          ai/ (providers,
   approval, reporting, events)           │                          presets)
        │             │                  │
   security/         memory/        windows/  computer/  vision/  browser/  voice/
   (permissions,     (SQLite        (apps,    (SendInput, (UIA,    (Chrome/  (System.Speech
   allowlists,       context,       files)    capture)    OCR)     Edge CDP) TTS/STT)
   audit)            export)             │
                                   database/ (SQLite schema, migrations)
```

Each crate has one job and is usable from tests on its own. See
[Architecture](documentation/ARCHITECTURE.md) for the pipeline, event model and data schema, and
[Security](documentation/SECURITY.md) for the threat model and controls.

## Data and privacy

NEXUS keeps everything in `%LOCALAPPDATA%\NEXUS AI` (override with the `NEXUS_DATA_DIR`
environment variable):

| Path | Contents |
| --- | --- |
| `nexus.db` | SQLite database: settings, conversations, messages, preferences, task runs and steps, permissions, allowlists, audit log |
| `workspace/` | NEXUS working folder (planner token `{workspace}`) |
| `screenshots/` | PNG screenshots taken by the agent |
| `browser-profile/` | Dedicated browser profile used by NEXUS automation |
| `exports/` | Default location for memory JSON exports |

No telemetry, no analytics, no hidden monitoring, no background service. The only network traffic
is what you configure: the AI provider you choose, web requests you ask the agent to make, and the
browser you ask NEXUS to drive. API keys are stored only in the local database and are never
included in exports. See [Security](documentation/SECURITY.md).

## Documentation

- [Architecture](documentation/ARCHITECTURE.md)
- [Security](documentation/SECURITY.md)
- [Changelog](CHANGELOG.md)

## License

MIT — see the workspace metadata in `Cargo.toml`.
