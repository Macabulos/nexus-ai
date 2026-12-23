// NEXUS end-to-end UI test.
//
//   node scripts/e2e-ui.mjs [--profile release] [--keep-data] [--attach]
//
// Starts the real NEXUS desktop app against a throw-away data folder with
// WebView2 remote debugging enabled and drives the actual interface over the
// Chrome DevTools Protocol. It runs real tasks (screenshot, window list, file
// create/write/read/delete, remember, emergency stop, local website in the
// NEXUS browser), answers the real approval dialogs, checks the views, and
// finally closes the app gracefully.
//
// Exit code 0 only when every check passed.

import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';
import { connectPage, sleep } from './cdp.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const profile = args.includes('--profile') ? args[args.indexOf('--profile') + 1] : 'debug';
const keepData = args.includes('--keep-data');
const attach = args.includes('--attach');
const PORT = Number(process.env.NEXUS_E2E_PORT || 9333);
const exe = path.join(root, 'target', profile, 'nexus.exe');
const shotsDir = path.join(root, 'scripts', '.preview');
fs.mkdirSync(shotsDir, { recursive: true });

const dataDir = attach ? null : fs.mkdtempSync(path.join(os.tmpdir(), 'nexus-e2e-'));
const desktopDir = path.join(os.homedir(), 'Desktop');
const runId = Date.now().toString(36);
const folderName = `nexus-e2e-${runId}`;

let passed = 0;
const failures = [];
const notes = [];
function check(name, condition, detail = '') {
  if (condition) {
    passed++;
    console.log(`PASS  ${name}${detail ? ` — ${detail}` : ''}`);
  } else {
    failures.push(`${name}${detail ? ` — ${detail}` : ''}`);
    console.log(`FAIL  ${name}${detail ? ` — ${detail}` : ''}`);
  }
}
function note(message) {
  notes.push(message);
  console.log(`NOTE  ${message}`);
}

// ---- Local test website for the browser task -------------------------------

const site = http.createServer((req, res) => {
  res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
  if (req.url && req.url.startsWith('/second')) {
    res.end('<!doctype html><html><head><title>Nexus E2E Second</title></head><body><h1>Second page</h1><p>Token zebra-99 lives here.</p><a href="/">Back home</a></body></html>');
  } else {
    res.end(
      '<!doctype html><html><head><title>Nexus E2E Home</title></head><body><h1>NEXUS browser end-to-end check</h1>' +
        '<p>Unique marker: pelican-77.</p><a href="/second">Go to the second page</a>' +
        '<form><input id="name" /><button type="button" id="go" onclick="document.getElementById(\'out\').textContent=\'clicked:\'+document.getElementById(\'name\').value">Send</button></form>' +
        '<div id="out">idle</div></body></html>',
    );
  }
});
await new Promise((resolve) => site.listen(0, '127.0.0.1', resolve));
const siteUrl = `http://127.0.0.1:${site.address().port}`;

// ---- Start NEXUS -----------------------------------------------------------

let child = null;
if (!attach) {
  if (!fs.existsSync(exe)) {
    console.error(`NEXUS executable not found: ${exe}\nBuild it first with: cargo build -p nexus-desktop`);
    process.exit(2);
  }
  child = spawn(exe, [], {
    env: {
      ...process.env,
      NEXUS_DATA_DIR: dataDir,
      // Its own folder: WebView2 refuses to start next to an open NEXUS with other browser arguments.
      WEBVIEW2_USER_DATA_FOLDER: path.join(dataDir, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
    },
    stdio: 'ignore',
  });
  child.on('exit', (code, signal) => note(`nexus.exe exited (code=${code}, signal=${signal})`));
}

const page = await connectPage(PORT, 40000);

const HELPERS = `
window.__t = {
  q: (s) => document.querySelector(s),
  qa: (s) => Array.from(document.querySelectorAll(s)),
  text: (s) => (document.querySelector(s)?.innerText ?? '').trim(),
  set: (el, value) => {
    const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype
      : el instanceof HTMLSelectElement ? HTMLSelectElement.prototype
      : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  },
  click: (s) => { const el = document.querySelector(s); if (!el) throw new Error('missing ' + s); el.click(); return true; },
  nav: (id) => { window.__t.click('[data-testid="nav-' + id + '"]'); return true; },
  send: async (text) => {
    window.__t.set(document.querySelector('[data-testid="composer"]'), text);
    for (let i = 0; i < 40; i++) {
      await new Promise((r) => setTimeout(r, 25));
      const b = document.querySelector('[data-testid="send"]');
      if (b && !b.disabled) { b.click(); return true; }
    }
    throw new Error('send button stayed disabled');
  },
  msgs: () => window.__t.qa('[data-testid="message"]').map((e) => ({ role: e.getAttribute('data-role'), text: e.innerText })),
  lastAssistant: () => { const a = window.__t.qa('[data-testid="message"][data-role="assistant"]'); return a.length ? a[a.length - 1].innerText : ''; },
  assistantCount: () => window.__t.qa('[data-testid="message"][data-role="assistant"]').length,
  toasts: () => window.__t.qa('.toast-msg').map((e) => e.textContent),
  steps: () => window.__t.qa('[data-testid="step"]').map((e) => ({ cls: e.className, text: e.innerText.replace(/\\s+/g, ' ').trim() })),
  clickButtonText: (label) => { const b = window.__t.qa('button').find((x) => x.textContent.trim().includes(label)); if (!b) return false; b.click(); return true; },
};
true;
`;

async function shot(name) {
  try {
    await page.screenshot(path.join(shotsDir, `${name}.png`));
  } catch (err) {
    note(`screenshot ${name} failed: ${err.message}`);
  }
}

/** Send a message and answer each approval dialog with the given decisions. */
async function runTask(text, responses = [], { timeout = 70000, between } = {}) {
  const before = await page.evaluate('window.__t.assistantCount()');
  await page.evaluate(`window.__t.send(${JSON.stringify(text)})`);
  const titles = [];
  let i = 0;
  const started = Date.now();
  for (;;) {
    if (Date.now() - started > timeout) throw new Error(`Timed out running task: ${text}`);
    const state = await page.evaluate(`(() => {
      if (document.querySelector('[data-testid="approval-modal"]')) return 'approval';
      if (document.querySelector('[data-testid="typing"]') || document.querySelector('[data-testid="cancel-task"]')) return 'busy';
      if (window.__t.assistantCount() > ${before}) return 'done';
      return 'wait';
    })()`);
    if (state === 'approval') {
      const title = await page.evaluate("window.__t.text('.approval-title')");
      const kind = responses[i] ?? 'deny';
      titles.push({ title, kind });
      if (between) await between(i, title);
      const selector =
        kind === 'always'
          ? '[data-testid="approval-always"]'
          : kind === 'once'
            ? '[data-testid="approval-allow"]'
            : kind === 'confirm'
              ? '[data-testid="approval-confirm"]'
              : '[data-testid="approval-deny"]';
      await page.evaluate(`window.__t.click('${selector}')`);
      i++;
      await sleep(140);
      continue;
    }
    if (state === 'done') {
      await page.waitFor(
        "!document.querySelector('[data-testid=\"typing\"]') && !document.querySelector('[data-testid=\"cancel-task\"]') && !document.querySelector('[data-testid=\"approval-modal\"]')",
        15000,
        'turn cleanup',
      );
      await sleep(350);
      break;
    }
    await sleep(120);
  }
  const reply = await page.evaluate('window.__t.lastAssistant()');
  return { reply, titles };
}

try {
  // ---- 1. Boot -------------------------------------------------------------
  await page.waitFor("!!document.querySelector('[data-testid=\"composer\"]')", 25000, 'app shell');
  await page.waitFor("!document.querySelector('[data-testid=\"boot\"]')", 20000, 'boot screen gone');
  await page.evaluate(HELPERS);

  check('window title is NEXUS AI', (await page.evaluate('document.title')) === 'NEXUS AI');
  check('five main sections in the rail', (await page.evaluate("window.__t.qa('.rail-item').length")) === 5);
  check('hero greeting is visible', (await page.evaluate("window.__t.text('.hero h2')")).includes('What should we do on your PC?'));
  check('offline planner is active by default', (await page.evaluate("window.__t.text('.model-chip')")).includes('Offline planner'));

  // ---- 2. Screenshot task with "Always allow" ------------------------------
  const shotTask = await runTask('Take a screenshot', ['always']);
  check('screenshot asks for screen permission', shotTask.titles[0]?.title.includes('view your screen'), JSON.stringify(shotTask.titles));
  check('screenshot reply reports verified success', /Done\./.test(shotTask.reply) && /verified/i.test(shotTask.reply) && /screenshot/i.test(shotTask.reply), shotTask.reply.split('\n')[0]);
  await page.waitFor("!!document.querySelector('[data-testid=\"screenshot\"] img')", 8000, 'screenshot preview');
  const shotSrc = await page.evaluate("window.__t.q('[data-testid=\"screenshot\"] img').src.slice(0, 22)");
  check('screenshot preview shows a PNG data URL', shotSrc === 'data:image/png;base64,', shotSrc);
  const stepList = await page.evaluate('window.__t.steps()');
  check('activity panel marks the screenshot step verified', stepList.length === 1 && stepList[0].cls.includes('is-ok') && stepList[0].text.includes('verified'), stepList[0]?.text ?? '');
  if (dataDir) {
    const files = fs.readdirSync(path.join(dataDir, 'screenshots')).filter((f) => f.endsWith('.png'));
    check('screenshot file saved on disk', files.length >= 1, files.join(', '));
  }
  await shot('ui-01-screenshot-task');

  // ---- 3. Window list with "Allow once" ------------------------------------
  const winTask = await runTask('List open windows', ['once']);
  check('window list asks for system info permission', winTask.titles[0]?.title.includes('system and window info'), JSON.stringify(winTask.titles));
  check('window list reply reports windows', /Done\./.test(winTask.reply) && /open window/i.test(winTask.reply), winTask.reply.replace(/\n/g, ' | ').slice(0, 140));

  // ---- 4. Files: create, write, read, delete (with confirmation) -----------
  const folderPath = path.join(desktopDir, folderName);
  const notePath = path.join(folderPath, 'note.txt');
  const madeFolder = await runTask(`Create a folder called ${folderName} on my desktop`, ['once']);
  check('create folder asks for file write permission', (madeFolder.titles[0]?.title ?? '').toLowerCase().includes('create and change files'), JSON.stringify(madeFolder.titles));
  check('create folder verified', /Created the folder/.test(madeFolder.reply), madeFolder.reply.replace(/\n/g, ' | ').slice(0, 140));
  check('folder exists on the real Desktop', fs.existsSync(folderPath), folderPath);

  const wrote = await runTask(`Write a file called ${folderName}/note.txt on my desktop with content Hello from NEXUS E2E`, ['once']);
  check('write file verified', /Wrote .* to /.test(wrote.reply), wrote.reply.replace(/\n/g, ' | ').slice(0, 160));
  check('file has the requested content', fs.existsSync(notePath) && fs.readFileSync(notePath, 'utf8') === 'Hello from NEXUS E2E', fs.existsSync(notePath) ? JSON.stringify(fs.readFileSync(notePath, 'utf8')) : 'missing');

  const readBack = await runTask(`Read the file {desktop}/${folderName}/note.txt`, ['once']);
  check('read file asks for file read permission', (readBack.titles[0]?.title ?? '').toLowerCase().includes('read files'), JSON.stringify(readBack.titles));
  check('read file reply contains the text', readBack.reply.includes('Hello from NEXUS E2E') && /Read /.test(readBack.reply), readBack.reply.replace(/\n/g, ' | ').slice(0, 160));

  const denied = await runTask(`Create a folder called ${folderName}-denied on my desktop`, ['deny']);
  check('denied permission blocks the step', /You denied this permission/.test(denied.reply) && !fs.existsSync(path.join(desktopDir, `${folderName}-denied`)), denied.reply.replace(/\n/g, ' | ').slice(0, 160));

  const delFile = await runTask(`Delete the file {desktop}/${folderName}/note.txt`, ['once', 'confirm']);
  check('delete file asks permission then confirmation', delFile.titles.length === 2 && delFile.titles[1].title.includes('Delete this file or folder'), JSON.stringify(delFile.titles));
  check('delete file verified and removed', /Deleted /.test(delFile.reply) && !fs.existsSync(notePath), delFile.reply.replace(/\n/g, ' | ').slice(0, 160));

  const delFolder = await runTask(`Delete the folder {desktop}/${folderName}`, ['once', 'confirm']);
  check('delete folder verified and removed', /Deleted /.test(delFolder.reply) && !fs.existsSync(folderPath), delFolder.reply.replace(/\n/g, ' | ').slice(0, 160));
  // Clean up if anything went wrong (so the user's Desktop stays clean).
  if (fs.existsSync(folderPath)) fs.rmSync(folderPath, { recursive: true, force: true });

  // ---- 5. Remember + Memory view -------------------------------------------
  const remember = await runTask('Remember that I prefer short answers', ['once', 'confirm']);
  check(
    'remember asks permission then confirmation',
    remember.titles.length === 2 && remember.titles[1].title.includes('Save this preference'),
    JSON.stringify(remember.titles),
  );
  check('remember reply confirms the saved note', /Saved\./.test(remember.reply) && remember.reply.includes('I prefer short answers'), remember.reply.replace(/\n/g, ' | ').slice(0, 160));

  await page.evaluate("window.__t.nav('memory')");
  await page.waitFor("!!document.querySelector('[data-testid=\"preference-row\"]')", 8000, 'preference row');
  const prefText = await page.evaluate("window.__t.text('[data-testid=\"preference-row\"]')");
  check('memory view lists the saved preference', prefText.includes('I prefer short answers'), prefText.replace(/\s+/g, ' ').slice(0, 100));
  await shot('ui-02-memory');
  await page.evaluate("window.__t.click('[data-testid=\"preference-row\"] .icon-btn')");
  await page.waitFor("!document.querySelector('[data-testid=\"preference-row\"]')", 8000, 'preference removed');

  // ---- 6. Emergency stop while a task is running ---------------------------
  await page.evaluate("window.__t.nav('chat')");
  await sleep(250);
  await page.evaluate("window.__t.send('Wait 10 seconds')");
  await page.waitFor("!!document.querySelector('[data-testid=\"approval-modal\"]')", 15000, 'wait permission');
  check('wait task asks for system info permission', (await page.evaluate("window.__t.text('.approval-title')")).includes('system and window info'));
  await page.evaluate("window.__t.click('[data-testid=\"approval-allow\"]')");
  await page.waitFor("!!document.querySelector('.step.is-running')", 10000, 'step running');
  await sleep(450);
  await page.evaluate("window.__t.click('[data-testid=\"stop-button\"]')");
  await page.waitFor("!!document.querySelector('[data-testid=\"emergency-banner\"]')", 10000, 'emergency banner');
  await page.waitFor("window.__t.lastAssistant().includes('Stopped.')", 15000, 'stopped reply');
  check('emergency stop halts the running task', (await page.evaluate("window.__t.lastAssistant()")).includes('Stopped.'));
  check('emergency banner and resume button are shown', await page.evaluate("!!document.querySelector('[data-testid=\"emergency-banner\"]') && !!document.querySelector('[data-testid=\"rail-resume\"]')"));
  await page.waitFor("!document.querySelector('[data-testid=\"typing\"]') && !document.querySelector('[data-testid=\"cancel-task\"]')", 10000, 'engine idle after stop');
  await shot('ui-03-emergency-stop');
  await page.evaluate("window.__t.click('[data-testid=\"resume-button\"]')");
  await page.waitFor("!document.querySelector('[data-testid=\"emergency-banner\"]')", 8000, 'banner cleared');
  check('resume clears the emergency stop', !(await page.evaluate("!!document.querySelector('[data-testid=\"emergency-banner\"]')")));
  // ---- Small bar and steering ----
  const fullWidth = await page.evaluate('window.outerWidth');
  await page.evaluate("window.__t.click('[data-testid=\"open-bar\"]')");
  await page.waitFor("document.querySelector('[data-testid=\"bar-input\"]') && window.innerHeight < 200", 8000, 'small bar');
  const sendBar = (text) =>
    page.evaluate(`(async () => {
      const input = document.querySelector('[data-testid="bar-input"]');
      window.__t.set(input, ${JSON.stringify(text)});
      await new Promise((r) => setTimeout(r, 60));
      input.form.requestSubmit();
    })()`);
  await sendBar('Wait 60 seconds');
  await page.waitFor("document.querySelector('[data-testid=\"approval-allow\"]') && window.innerHeight > 400", 15000, 'permission question in the bar');
  const allow = await page.evaluate("(() => { const r = document.querySelector('[data-testid=\"approval-allow\"]').getBoundingClientRect(); return r.top >= 0 && r.bottom <= window.innerHeight; })()");
  check('the bar grows so the permission buttons fit', allow);
  await shot('bar-permission');
  await page.evaluate("window.__t.click('[data-testid=\"approval-allow\"]')");
  await page.waitFor("!!document.querySelector('[data-testid=\"bar-stop\"]')", 8000, 'bar shows Stop');
  await sleep(600);
  await shot('bar');
  const steered = Date.now();
  await sendBar('What is my system info?');
  await page.waitFor("!!document.querySelector('[data-testid=\"approval-allow\"]')", 15000, 'permission for the new instruction');
  await page.evaluate("window.__t.click('[data-testid=\"approval-allow\"]')");
  await page.waitFor("!document.querySelector('[data-testid=\"bar-stop\"]') && /Windows/.test(window.__t.text('[data-testid=\"bar-status\"]'))", 25000, 'the new instruction');
  check('a new instruction in the bar replaces the running task', Date.now() - steered < 25000, `${Date.now() - steered} ms`);
  await page.evaluate("window.__t.click('[data-testid=\"bar-expand\"]')");
  await page.waitFor(`document.querySelector('[data-testid="composer"]') && Math.abs(window.outerWidth - ${fullWidth}) < 4`, 8000, 'full window');
  check('the full window comes back from the bar', true);

  check('composer works again after resume', await page.evaluate("!document.querySelector('[data-testid=\"composer\"]').disabled"));

  // ---- 7. History view ------------------------------------------------------
  await page.evaluate("window.__t.nav('history')");
  await page.waitFor("window.__t.qa('[data-testid=\"task-row\"]').length >= 4", 10000, 'history rows');
  const taskRows = await page.evaluate("window.__t.qa('[data-testid=\"task-row\"]').length");
  await sleep(500);
  const detailText = await page.evaluate("window.__t.text('[data-testid=\"task-detail\"]')");
  check('history lists the executed tasks', taskRows >= 6, `${taskRows} tasks`);
  check('task detail shows the report and steps', /report/i.test(detailText) && /steps/i.test(detailText), detailText.replace(/\s+/g, ' ').slice(0, 110));
  await shot('ui-04-history');

  // ---- 8. Security view -----------------------------------------------------
  await page.evaluate("window.__t.nav('security')");
  await page.waitFor("window.__t.qa('[data-testid^=\"perm-screen_capture\"]').length >= 3", 10000, 'permission rows');
  const permRowCount = await page.evaluate("window.__t.qa('[data-testid^=\"perm-\"]').length");
  check('twelve permissions are listed', permRowCount >= 36, `${permRowCount} controls`);
  // The page refreshes the permissions after it opens.
  await page.waitFor("window.__t.text('[data-testid=\"perm-screen_capture\"] .seg.is-active') === 'Allow'", 8000, 'screen capture allowed');
  const screenMode = await page.evaluate("window.__t.text('[data-testid=\"perm-screen_capture\"] .seg.is-active')");
  check('screen capture shows "Allow" after Always allow', screenMode === 'Allow', screenMode);
  const auditText = await page.evaluate("window.__t.text('[data-testid=\"audit-table\"] tbody')");
  check('audit log records the emergency stop', auditText.includes('emergency_stop.triggered'), auditText.replace(/\s+/g, ' ').slice(0, 120));
  check('audit log records approvals and tool calls', auditText.includes('approval.responded') || auditText.includes('tool.execute'));

  // Change a permission through the UI and back.
  await page.evaluate("window.__t.click('[data-testid=\"perm-system_info-always\"]')");
  await page.waitFor("window.__t.text('[data-testid=\"perm-system_info\"] .seg.is-active') === 'Allow'", 8000, 'system info allowed');
  check('permission change applies immediately', true);
  await page.evaluate("window.__t.click('[data-testid=\"perm-system_info-ask\"]')");
  await page.waitFor("window.__t.text('[data-testid=\"perm-system_info\"] .seg.is-active') === 'Ask'", 8000, 'system info ask again');

  // Browser domain policy toggle.
  await page.evaluate("window.__t.click('[data-testid=\"domain-toggle\"]')");
  await page.waitFor("window.__t.text('.domain-status').includes('Allowlist only')", 8000, 'domain policy on');
  check('domain allowlist toggle works', true);
  await page.evaluate("window.__t.click('[data-testid=\"domain-toggle\"]')");
  await page.waitFor("window.__t.text('.domain-status').includes('Open browsing')", 8000, 'domain policy off');
  await shot('ui-05-security');

  // ---- 9. Settings: provider, voice test -----------------------------------
  await page.evaluate("window.__t.nav('settings')");
  await page.waitFor("!!document.querySelector('[data-testid=\"engine-badge\"]')", 8000, 'settings view');
  const toolCount = await page.evaluate("window.__t.qa('.tool-chips code').length");
  check('settings list the registered tools', toolCount >= 35, `${toolCount} tools`);

  // Configure a custom endpoint that is not reachable, save and test it.
  await page.evaluate("window.__t.set(window.__t.q('[data-testid=\"provider-preset\"]'), 'custom')");
  await sleep(300);
  await page.evaluate("window.__t.set(window.__t.q('[data-testid=\"provider-base-url\"]'), 'http://127.0.0.1:9/v1')");
  await page.evaluate("window.__t.set(window.__t.q('[data-testid=\"provider-model\"]'), 'tiny-test-model')");
  await page.evaluate("window.__t.click('[data-testid=\"save-provider\"]')");
  await page.waitFor("window.__t.text('[data-testid=\"engine-badge\"]') !== 'Offline planner'", 8000, 'provider saved');
  const savedBadge = await page.evaluate("window.__t.text('[data-testid=\"engine-badge\"]')");
  check('saving a provider switches the AI engine', savedBadge !== 'Offline planner', savedBadge);

  await page.evaluate("window.__t.click('[data-testid=\"test-provider\"]')");
  await page.waitFor("!!document.querySelector('[data-testid=\"provider-test-result\"]')", 20000, 'provider test result');
  const testText = await page.evaluate("window.__t.text('[data-testid=\"provider-test-result\"]')");
  check('connection test reports a clear failure for a dead endpoint', testText.length > 10 && /could not|failed|error|refused|connect/i.test(testText), testText.slice(0, 120));
  await shot('ui-06-settings-provider');

  // Back to offline planner.
  await page.evaluate("window.__t.set(window.__t.q('[data-testid=\"provider-preset\"]'), 'offline')");
  await sleep(300);
  await page.evaluate("window.__t.click('[data-testid=\"save-provider\"]')");
  await page.waitFor("window.__t.text('[data-testid=\"engine-badge\"]') === 'Offline planner'", 8000, 'offline planner restored');
  check('offline planner can be selected again', (await page.evaluate("window.__t.text('[data-testid=\"engine-badge\"]')")) === 'Offline planner');

  // Voice test (uses the real Windows speech voice; informational).
  await page.evaluate("window.__t.clickButtonText('Test voice')");
  await sleep(2600);
  const voiceToasts = await page.evaluate('window.__t.toasts()');
  note(`voice test -> titlebar phase "${await page.evaluate("window.__t.text('.titlebar-phase')")}", toasts: ${JSON.stringify(voiceToasts)}`);
  await shot('ui-07-settings');
  await sleep(1200);

  // ---- 10. Browser task against the local test website ---------------------
  await page.evaluate("window.__t.nav('chat')");
  await sleep(300);
  const browserTask = await runTask(`Go to ${siteUrl} and read the page`, ['always'], { timeout: 100000 });
  check('browser task asks for browser permission', (browserTask.titles[0]?.title ?? '').includes('browser'), JSON.stringify(browserTask.titles));
  check('browser task reads the page and reports the marker', browserTask.reply.includes('pelican-77') && /Done\./.test(browserTask.reply), browserTask.reply.replace(/\n/g, ' | ').slice(0, 180));
  const browserSteps = await page.evaluate('window.__t.steps()');
  check('browser task has two verified steps', browserSteps.length === 2 && browserSteps.every((s) => s.cls.includes('is-ok') && s.text.includes('verified')), JSON.stringify(browserSteps.map((s) => s.text.slice(0, 48))));
  await shot('ui-08-browser-task');

  // ---- 11. Wipe memory through the UI --------------------------------------
  await page.evaluate("window.__t.nav('memory')");
  await page.waitFor("!!document.querySelector('[data-testid=\"wipe-memory\"]')", 8000, 'memory view');
  await page.evaluate("window.__t.click('[data-testid=\"wipe-memory\"]')");
  await page.waitFor("!!document.querySelector('[data-testid=\"wipe-modal\"]')", 5000, 'wipe dialog');
  await page.evaluate("window.__t.click('[data-testid=\"wipe-confirm\"]')");
  await page.waitFor("!document.querySelector('[data-testid=\"wipe-modal\"]')", 8000, 'wipe done');
  await sleep(500);
  await page.evaluate("window.__t.nav('chat')");
  await sleep(400);
  const afterWipe = await page.evaluate("({ convos: window.__t.qa('.convo').length, msgs: window.__t.qa('[data-testid=\"message\"]').length, hero: !!document.querySelector('.hero') })");
  check('wiping memory clears conversations and the chat', afterWipe.convos === 0 && afterWipe.msgs === 0 && afterWipe.hero, JSON.stringify(afterWipe));

  // ---- 12. Close the app gracefully (must close the NEXUS browser too) -----
  await page.evaluate("document.querySelector('.win-btn.win-close').click()");
  let exited = true;
  if (child) {
    exited = await new Promise((resolve) => {
      if (child.exitCode !== null) return resolve(true);
      const timer = setTimeout(() => resolve(false), 20000);
      child.once('exit', () => {
        clearTimeout(timer);
        resolve(true);
      });
    });
    check('app exits cleanly from the close button', exited);
  } else {
    note('attached mode: window close requested');
  }
  page.close();

  if (child && exited && dataDir) {
    await sleep(1200);
    let removed = false;
    try {
      fs.rmSync(dataDir, { recursive: true, force: true, maxRetries: 8, retryDelay: 400 });
      removed = !fs.existsSync(dataDir);
    } catch (err) {
      note(`temp data dir cleanup warning: ${err.message}`);
    }
    check('NEXUS browser released its profile folder (temp data removed)', removed);
  }
} catch (err) {
  failures.push(`fatal: ${err.message}`);
  console.error('FATAL', err);
  await shot('ui-failure').catch(() => {});
  try {
    await page.evaluate("!!window.__t || (window.__t = { toasts: () => Array.from(document.querySelectorAll('.toast-msg')).map(e => e.textContent) })");
    note(`page state at failure: ${JSON.stringify(await page.evaluate("({ toasts: window.__t.toasts(), phase: document.querySelector('.titlebar-phase')?.textContent, bar: document.querySelector('.bar')?.innerText, modal: document.querySelector('.approval-title')?.textContent ?? null })"))}`);
  } catch {
    // ignore
  }
} finally {
  site.close();
  if (child && child.exitCode === null) {
    // Force close the process tree so no test instance stays behind.
    spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
  }
  if (dataDir && !keepData && !attach) {
    await sleep(800);
    try {
      fs.rmSync(dataDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
    } catch {
      // ignore
    }
  }
  if (fs.existsSync(path.join(desktopDir, `${folderName}-denied`))) {
    fs.rmSync(path.join(desktopDir, `${folderName}-denied`), { recursive: true, force: true });
  }
}

console.log('\n================ E2E SUMMARY ================');
console.log(`passed: ${passed}   failed: ${failures.length}`);
for (const f of failures) console.log(`  FAIL: ${f}`);
for (const n of notes) console.log(`  note: ${n}`);
process.exit(failures.length === 0 ? 0 : 1);
