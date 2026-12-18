// Minimal Chrome DevTools Protocol client over WebSocket for the NEXUS UI
// end-to-end checks. No third-party dependencies besides `ws`.

import WebSocket from 'ws';
import http from 'node:http';
import fs from 'node:fs';

export function getJson(url) {
  return new Promise((resolve, reject) => {
    http
      .get(url, (res) => {
        let body = '';
        res.setEncoding('utf8');
        res.on('data', (chunk) => (body += chunk));
        res.on('end', () => {
          try {
            resolve(JSON.parse(body));
          } catch (err) {
            reject(new Error(`Invalid JSON from ${url}: ${err.message}`));
          }
        });
      })
      .on('error', reject);
  });
}

/** Connect to the first WebView2 page target on the debugging port. */
export async function connectPage(port = 9333, timeoutMs = 30000) {
  const started = Date.now();
  let target = null;
  while (Date.now() - started < timeoutMs) {
    try {
      const list = await getJson(`http://127.0.0.1:${port}/json`);
      target = list.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
      if (target) break;
    } catch {
      // WebView2 is not ready yet.
    }
    await sleep(400);
  }
  if (!target) throw new Error(`No page target on port ${port}. Is NEXUS running with remote debugging?`);

  const ws = new WebSocket(target.webSocketDebuggerUrl, { perMessageDeflate: false, maxPayload: 256 * 1024 * 1024 });
  await new Promise((resolve, reject) => {
    ws.once('open', resolve);
    ws.once('error', reject);
  });

  let nextId = 1;
  const pending = new Map();
  ws.on('message', (raw) => {
    let msg;
    try {
      msg = JSON.parse(raw.toString());
    } catch {
      return;
    }
    if (msg.id && pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(new Error(`${msg.error.message} ${msg.error.data ?? ''}`.trim()));
      else resolve(msg.result);
    }
  });

  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      pending.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params }));
      setTimeout(() => {
        if (pending.has(id)) {
          pending.delete(id);
          reject(new Error(`CDP timeout: ${method}`));
        }
      }, 45000);
    });

  const evaluate = async (expression, awaitPromise = true) => {
    const result = await send('Runtime.evaluate', {
      expression,
      awaitPromise,
      returnByValue: true,
      userGesture: true,
    });
    if (result.exceptionDetails) {
      const desc = result.exceptionDetails.exception?.description ?? result.exceptionDetails.text;
      throw new Error(`Evaluation failed: ${desc}`);
    }
    return result.result?.value;
  };

  const screenshot = async (file) => {
    const result = await send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(file, Buffer.from(result.data, 'base64'));
    return file;
  };

  const waitFor = async (expression, timeoutMs = 20000, label = expression) => {
    const start = Date.now();
    for (;;) {
      const value = await evaluate(expression);
      if (value) return value;
      if (Date.now() - start > timeoutMs) throw new Error(`Timed out waiting for: ${label}`);
      await sleep(150);
    }
  };

  return {
    send,
    evaluate,
    screenshot,
    waitFor,
    close: () => {
      try {
        ws.close();
      } catch {
        // ignore
      }
    },
  };
}

export function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
