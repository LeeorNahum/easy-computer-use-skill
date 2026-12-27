// How long it takes to bring a window forward while a Store app has the front, and to bring the Store app forward. And whether the front
// goes back after a key in it.
import { Client, testEnv } from '../program/fakes.mjs';
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { done, ends, helper, sleep, target, watcher } from './desk.mjs';
const env = testEnv().env, trace = env.ECU_TRACE = join(env.ECU_STATE_DIR, 'trace.txt'); mkdirSync(env.ECU_STATE_DIR, { recursive: true });
const out = { rounds: [] }, desk = helper(), front = helper('front', env), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160), other = await target(desk, 'wpf', 'Ecu Other', 420, 260);
  const opened = (await agent.call('open_app', { name: 'Calculator', new_window: true })).structuredContent;
  ends.push(() => agent.call('manage_window', { window: opened.window, action: 'close' }));
  const calc = (await desk.ask('test.find', { title: 'Calculator' })).find((w) => w.class === 'ApplicationFrameWindow');
  await sleep(3500); // a window that was just opened is kept behind for 3 s, and bringing it forward from here is not known to the server
  const watch = watcher('store'); await watch.ready();
  const show = async (w) => { const from = Date.now(), r = await front.request('front.show', { hwnd: w.hwnd }), ms = Date.now() - from; await sleep(400); return `${r.ok ? (r.result.front ? 'said front' : 'said not') : r.error.code} after ${ms} ms, ${(await desk.ask('test.window', { hwnd: w.hwnd })).front ? 'is' : 'is not'} in front`; };
  for (let i = 0; i < 2; i++) out.rounds.push({ calculator: await show(calc), coverAfterIt: await show(cover), other: await show(other), coverAfterOther: await show(cover) });
  // Single keys with the real keyboard in Calculator, with another window in front before each. Every one has to arrive, and the front
  // has to be back each time.
  const display = async () => { const n = (await desk.ask('ui.read', { hwnd: calc.hwnd })).nodes.map((one) => one.name).find((one) => /display is/i.test(one ?? '')); return n?.replace(/\D/g, ''); };
  out.typed = [];
  for (let set = 0; set < 3; set++) {
    await front.request('front.input', { hwnd: calc.hwnd, steps: [{ key: 0x1B }, { wait: 80 }, { key: 0x1B }] }); await sleep(300);
    const wanted = '123456789123456', away = []; let back = 0, unsure = 0;
    await show(set % 2 ? other : cover);
    for (const digit of wanted) { const r = await front.request('front.input', { hwnd: calc.hwnd, steps: [{ key: digit.charCodeAt(0) }] }); if (r.ok) away.push(r.result.input.awayMs); else (out.errors ??= []).push(`${digit}: ${r.error.code} ${r.error.message} person ${r.error.data?.input?.person}`); unsure += r.result?.state === 'unsure'; back += (await desk.ask('test.window', { hwnd: (set % 2 ? other : cover).hwnd })).front; }
    await sleep(300); const shows = await display();
    out.typed.push({ arrived: shows === wanted, shows, back: `${back} of ${wanted.length}`, unsure, awayMs: [Math.min(...away), Math.max(...away)] });
  }
  // Whoever is none of these three is somebody else at work on this desktop
  const counts = {}; for (const l of watch.now()) if (l.kind === 'front') counts[l.who.replace(/\[.*/, '')] = (counts[l.who.replace(/\[.*/, '')] ?? 0) + 1;
  out.fronts = counts; out.input = watch.now().filter((l) => l.kind === 'input').reduce((a, l) => ({ realKeys: a.realKeys + l.realKeys, realMouse: a.realMouse + l.realMouse }), { realKeys: 0, realMouse: 0 });
  out.trace = existsSync(trace) ? [...new Set(readFileSync(trace, 'utf8').split('\n').map((l) => l.slice(14)))].slice(0, 12) : [];
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
