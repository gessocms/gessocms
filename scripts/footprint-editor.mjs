#!/usr/bin/env node
// What the editor costs in the browser of whoever has it open: processor time and
// requests while nobody does anything and while its tab is in the background, long
// tasks while typing, and memory after pages were opened and closed many times.
//
//   node scripts/footprint-editor.mjs CHROMIUM JOB
//
// JOB is JSON: {base, cookies: {name: value}, page, other, item, idle}. The answer is
// JSON too. scripts/footprint.py starts a server with content and calls this.
// Nothing but Node: it talks to the browser through its own debugging port.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const [chromium, job] = process.argv.slice(2);
const { base, cookies, page, other, item, idle } = JSON.parse(job);
const MB = 1024 * 1024;
const nap = (ms) => new Promise((done) => setTimeout(done, ms));

const profile = mkdtempSync(join(tmpdir(), 'gesso-browser-'));
const browser = spawn(chromium, [
  '--headless', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--no-first-run',
  '--disable-background-networking', '--disable-component-update', '--enable-precise-memory-info',
  ...(process.env.CI ? ['--no-sandbox'] : []), 'about:blank',
], { stdio: ['ignore', 'ignore', 'pipe'] });

async function stop() {
  const gone = new Promise((done) => browser.once('exit', done));
  browser.kill();
  await Promise.race([gone, nap(5000)]);
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
}

function connect(url) {
  const socket = new WebSocket(url);
  const open = new Map();
  let last = 0;
  socket.onmessage = ({ data }) => {
    const { id, result, error } = JSON.parse(data);
    const waiting = open.get(id);
    open.delete(id);
    if (error) waiting?.no(new Error(error.message));
    else waiting?.yes(result);
  };
  const send = (method, params = {}, sessionId) => new Promise((yes, no) => {
    open.set(++last, { yes, no });
    socket.send(JSON.stringify({ id: last, method, params, sessionId }));
  });
  return new Promise((yes, no) => {
    socket.onopen = () => yes(send);
    socket.onerror = () => no(new Error('the browser does not answer'));
  });
}

// Runs in the page before anything else does.
const watch = `
  window.seen = { frames: 0, requests: 0, long: [] };
  const frame = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (f) => { seen.frames++; return frame(f); };
  const get = window.fetch.bind(window);
  window.fetch = (...a) => { seen.requests++; return get(...a); };
  new PerformanceObserver((l) => l.getEntries().forEach((e) => seen.long.push(e.duration))).observe({ type: 'longtask' });
`;

async function run() {
  const address = await new Promise((yes, no) => {
    let text = '';
    browser.stderr.on('data', (part) => {
      text += part;
      const found = /DevTools listening on (\S+)/.exec(text);
      if (found) yes(found[1]);
    });
    browser.once('exit', () => no(new Error(`the browser did not start: ${text}`)));
  });
  const send = await connect(address);
  const { targetId } = await send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
  const tab = (method, params) => send(method, params, sessionId);
  for (const part of ['Page', 'Runtime', 'Performance', 'Network']) await tab(`${part}.enable`);
  await tab('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  for (const [name, value] of Object.entries(cookies)) {
    // A name with this prefix has to come from https, which localhost counts as.
    const secure = name.startsWith('__Host-');
    await tab('Network.setCookie', { name, value, secure, path: '/', url: secure ? base.replace('http:', 'https:') : base });
  }
  await tab('Page.addScriptToEvaluateOnNewDocument', { source: watch });

  const read = async (expression) => {
    const { result, exceptionDetails } = await tab('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  const until = async (expression) => {
    for (let i = 0; i < 300; i++) {
      if (await read(`!!(${expression})`)) return;
      await nap(50);
    }
    throw new Error(`never came: ${expression}; the page says: ${await read('document.body.innerText.slice(0, 300)')}`);
  };
  const metrics = async () => Object.fromEntries((await tab('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
  const heap = async () => {
    await tab('HeapProfiler.collectGarbage');
    return (await metrics()).JSHeapUsedSize / MB;
  };
  const rest = async () => {
    await read('void (seen.frames = seen.requests = 0)');
    const before = await metrics();
    await nap(idle * 1000);
    const after = await metrics();
    const { frames, requests } = await read('seen');
    const minute = 60 / idle;
    return {
      cpu_ms_per_min: (after.TaskDuration - before.TaskDuration) * 1000 * minute,
      frames_per_min: frames * minute,
      requests_per_min: requests * minute,
    };
  };
  const show = async (search, sign) => {
    await tab('Page.navigate', { url: `${base}/editor/?${search}` });
    await until(sign);
    await nap(1500);
  };

  const found = {};
  await show(`page=${page}`, "document.querySelector('iframe, .canvas')");
  found['browser, page open'] = { ...(await rest()), heap_mb: await heap() };

  // What a browser says of a tab in the background. The tab of a headless one never is.
  await read(`Object.defineProperty(document, 'hidden', { get: () => true, configurable: true });
    Object.defineProperty(document, 'visibilityState', { get: () => 'hidden', configurable: true });
    void document.dispatchEvent(new Event('visibilitychange'))`);
  await nap(1000);
  found['browser, in the background'] = await rest();

  await show(`page=${page}`, "document.querySelector('iframe, .canvas')");
  const turn = async () => {
    for (const id of [other, page]) {
      // Held by the window, or the browser may collect what only this script waits for.
      await read(`window.opening = __gesso.openPage(${JSON.stringify(id)}).then(() => true)`);
      await nap(150);
    }
  };
  for (let i = 0; i < 5; i++) await turn();
  const first = await heap();
  for (let i = 0; i < 30; i++) await turn();
  found['browser, 60 pages later'] = { heap_grown_mb: Math.max(0, (await heap()) - first) };

  // An hour of work: a change every six seconds, and saved like any other.
  const change = async (from, many) => {
    await read(`window.working = (async () => {
      const { store, flushPersist } = __gesso;
      for (let i = ${from}; i < ${from + many}; i++) {
        const { root } = store.getState().page;
        store.apply([{ op: 'set_style', id: root.children[0].id, prop: 'padding-top', value: i % 200 + 'px' }]);
        await new Promise((done) => requestAnimationFrame(done));
        if (i % 10 === 9) await flushPersist();
      }
      return true;
    })()`);
  };
  await change(0, 200);
  const started = await heap();
  await change(200, 600);
  if (!(await read(`JSON.stringify(__gesso.store.getState().page.root).includes('"padding-top":"199px"')`))) {
    throw new Error('the changes did not arrive');
  }
  found['browser, 600 changes later'] = { heap_grown_mb: Math.max(0, (await heap()) - started) };

  const text = '.ProseMirror[contenteditable=true]';
  await show(`item=${item}`, `document.querySelector('${text}')`);
  await read(`document.querySelector('${text}').focus(); void (seen.long = [])`);
  const before = await metrics();
  const words = 'The stone garden opens in spring. '.repeat(6);
  for (const key of words) {
    await tab('Input.dispatchKeyEvent', { type: 'keyDown', text: key, key });
    await tab('Input.dispatchKeyEvent', { type: 'keyUp', key });
    await nap(25);
  }
  await nap(500);
  if (!(await read(`document.querySelector('${text}').textContent.includes('stone garden opens in spring')`))) {
    throw new Error('the text did not arrive');
  }
  const after = await metrics();
  const { long } = await read('seen');
  found['browser, typing'] = {
    cpu_ms_per_key: ((after.TaskDuration - before.TaskDuration) * 1000) / words.length,
    long_tasks: long.length,
    longest_ms: Math.max(0, ...long),
  };
  return found;
}

try {
  console.log(JSON.stringify(await run()));
} catch (error) {
  console.error(String(error));
  process.exitCode = 1;
} finally {
  await stop();
}
