// The server and the app's helper end together in the middle of the invisible step, while two sessions stay open and make no call.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until } from './desk.mjs';
const out = [], env = { ...testEnv().env, ECU_HOLD_STEP_MS: '3000' };
const eye = helper(); await eye.ready;
const a = new Client(env), b = new Client(env); await a.init(); await b.init();
try {
  const cover = await target(eye, 'forms', 'Ecu Cover', 180, 130); await eye.ask('test.over', { hwnd: cover.hwnd, on: true });
  const p = await page(eye, { size: [500, 400] }); await until(() => p.got().some((e) => e.got === 'started'), 12_000); await sleep(600);
  const look = async () => { const { title, class: _, page: __, above: ___, below: ____, place, ...rest } = await eye.ask('test.window', { hwnd: p.hwnd }); return JSON.stringify(rest); };
  for (const how of ['covered', 'minimized']) {
    if (how === 'minimized') { await eye.ask('test.show', { hwnd: p.hwnd, how: 7 }); await sleep(700); }
    const before = await look();
    const window = (await a.call('list_windows')).structuredContent.windows.find((w) => w.title === 'Ecu Page').window;
    const call = a.call('press_key', { window, key: 'F8' });
    const changed = await until(async () => await look() !== before, 8000, 30); await sleep(300);
    const { helpers, server } = (await b.call('status')).structuredContent;
    const pids = [server.pid, ...helpers.map((h) => h.pid).filter(Boolean)];
    for (const pid of pids) try { process.kill(pid); } catch {}
    const began = Date.now(), back = await until(async () => await look() === before, 15_000, 40);
    out.push({ how, changed: !!changed, killed: pids.length, backAfterMs: back ? Date.now() - began : null, answer: text(await call).slice(0, 90) });
    await sleep(1500);
  }
} catch (error) { out.push(error.stack); }
a.kill(); b.kill();
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
