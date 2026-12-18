// Quick visual snapshot of the running NEXUS window (expects remote debugging
// on port 9333, see scripts/e2e-ui.mjs).
//
//   node scripts/ui-snapshot.mjs <out-name> [js-to-run-before]

import path from 'node:path';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { connectPage, sleep } from './cdp.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const outDir = path.join(root, 'scripts', '.preview');
fs.mkdirSync(outDir, { recursive: true });

const name = process.argv[2] || 'ui';
const before = process.argv[3] || '';

const page = await connectPage(9333);
try {
  if (before) {
    const value = await page.evaluate(before);
    console.log('eval:', typeof value === 'string' ? value : JSON.stringify(value));
    await sleep(600);
  }
  const file = path.join(outDir, `${name}.png`);
  await page.screenshot(file);
  const info = await page.evaluate(`JSON.stringify({
    title: document.title,
    boot: !!document.querySelector('[data-testid="boot"]'),
    bootLeaving: !!document.querySelector('.boot-leaving'),
    view: document.querySelector('.chat-main h1, .page-head h1')?.textContent ?? null,
    messages: document.querySelectorAll('[data-testid="message"]').length,
    toasts: Array.from(document.querySelectorAll('.toast-msg')).map(e => e.textContent),
    size: [window.innerWidth, window.innerHeight]
  })`);
  console.log('page:', info);
  console.log('saved:', file);
} finally {
  page.close();
}
