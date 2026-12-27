// A helper that ends in the middle of the invisible step, and the program that starts next putting the window back
import { spawn } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { program, testEnv } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until } from './desk.mjs';
const out = [];
const eye = helper(), front = helper('front'); await eye.ready; await front.ready;
try {
  const cover = await target(eye, 'forms', 'Ecu Cover', 180, 130);
  await eye.ask('test.over', { hwnd: cover.hwnd, on: true });
  const forms = await target(eye, 'forms', 'Ecu Classic', 220, 170);
  const p = await page(eye, { size: [500, 400] });
  await until(() => p.got().some((e) => e.got === 'started'), 12_000); await sleep(500);
  const look = async (w) => { const { title, class: _, page: __, above: ___, below: ____, ...rest } = await eye.ask('test.window', { hwnd: w.hwnd }); if (rest.minimized) delete rest.place; return JSON.stringify(rest); };
  for (const [name, w, minimized, at] of [['edge covered', p], ['classic covered', forms], ['edge covered, on the way back', p, false, 'before it shows'], ['edge minimized', p, true], ['edge minimized, on the way back', p, true, 'while minimizing'], ['classic minimized, on the way back', forms, true, 'before it shows']]) {
    if (minimized) { await eye.ask('test.show', { hwnd: w.hwnd, how: 7 }); await sleep(600); }
    // A window in front needs no step out of sight, and Edge can take the front as it opens
    await front.ask('front.show', { hwnd: cover.hwnd }); await sleep(300);
    const before = await look(w), { env } = testEnv();
    if (JSON.parse(before).front) throw new Error(`${name}: it has the front, so there is nothing to test`);
    const h = helper('app 1', at ? { ...env, ECU_STOP: at } : env); await h.ready;
    h.request('test.unseen', { hwnd: w.hwnd, ms: 200, exit: !at });
    const code = await h.gone, during = await look(w), records = readdirSync(env.ECU_STATE_DIR).filter((f) => f.startsWith('window-')).length;
    const next = spawn(program, ['mcp'], { env, stdio: ['pipe', 'ignore', 'ignore'] }), began = Date.now();
    const same = await until(async () => await look(w) === before, 6000, 30), backAfterMs = same ? Date.now() - began : null;
    const kept = () => readdirSync(env.ECU_STATE_DIR).filter((f) => f.startsWith('window-')).length;
    // The front can take a moment longer to go back than the window
    await until(() => !kept(), 5000, 30); const recordGoneMs = kept() ? null : Date.now() - began;
    out.push({ name, code, leftChanged: during !== before, records, backAfterMs, recordGoneMs, frontGoneMinimized: minimized ? !JSON.parse(await look(w)).front : undefined, now: same ? undefined : [before, await look(w)] });
    next.stdin.end();
  }
} catch (error) { out.push(error.stack); }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
