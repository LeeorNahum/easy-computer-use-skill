// A window brought forward on purpose right after an action in it stays there, though the watch over the front still runs from that action:
// in the helper that did both, in a window with two processes, and in Chrome while Easy Browser Use has the lock. And a step that hangs with
// the lock does not keep it.
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, ends, helper, page, sleep, target, until } from './desk.mjs';
const env = testEnv().env, trace = env.ECU_TRACE = join(env.ECU_STATE_DIR, 'trace.txt'); mkdirSync(env.ECU_STATE_DIR, { recursive: true });
const seen = (from) => existsSync(trace) ? readFileSync(trace, 'utf8').split('\n').filter((l) => Number(l.slice(0, 13)) >= from).map((l) => `${l.slice(0, 13) - from}${l.slice(13)}`).slice(0, 12) : [];
const out = {}, desk = helper('app 0', env), front = helper('front', env), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160), p = await page(desk, { size: [500, 400] });
  await until(() => p.got().some((e) => e.got === 'started'), 12_000);
  const behind = async () => { await front.ask('front.show', { hwnd: cover.hwnd }); await sleep(2200); };
  const stays = async (hwnd) => { await sleep(2300); return (await desk.ask('test.window', { hwnd })).front; };
  await behind();
  const [x, y] = p.rect;
  const acted = await front.request('ui.click', { hwnd: p.hwnd, at: [x + 300, y + 200] });
  await front.ask('front.show', { hwnd: p.hwnd });
  out.sameHelper = { acted: acted.ok || acted.error.code, stays: await stays(p.hwnd) };
  // Calculator: the frame is of one process, and what it shows of another
  const opened = (await agent.call('open_app', { name: 'Calculator', new_window: true })).structuredContent;
  ends.push(() => agent.call('manage_window', { window: opened.window, action: 'close' }));
  const calc = (await desk.ask('test.find', { title: 'Calculator' }))[0]; await behind();
  await desk.request('ui.click', { hwnd: calc.hwnd, at: [calc.rect[0] + 100, calc.rect[1] + 200] });
  await desk.ask('stage.unmind', { hwnd: calc.hwnd, stays: true }); await front.ask('front.show', { hwnd: calc.hwnd });
  out.twoProcesses = { stays: await stays(calc.hwnd) };
  // And without a word that it is on purpose, the watch still works there
  out.notTold = {};
  for (const [name, w, at] of [['edge', p, [x + 300, y + 200]], ['calculator', calc, [calc.rect[0] + 100, calc.rect[1] + 200]]]) {
    await behind(); const from = Date.now(), did = await desk.request('ui.click', { hwnd: w.hwnd, at }), clicked = Date.now() - from; await front.ask('front.show', { hwnd: w.hwnd });
    out.notTold[name] = { goesBack: !(await stays(w.hwnd)), did: did.ok || did.error.code, clicked, shown: Date.now() - from, pid: w.pid, class: w.class, trace: seen(from).filter((l) => !/second way/.test(l)) };
  }
  // A step that hangs with the lock
  const hung = await front.request('front.hang', { ms: 12_000, timeoutMs: 600 });
  await until(() => front.retired, 2000, 20); out.hang = { code: hung.error?.code, unsure: !!hung.error?.data?.outcomeUnknown, replaced: !!front.retired };
  front.child.stdin.end(); await front.gone;
  const next = helper('front'); await next.ready; const from = Date.now(); const shown = await next.request('front.show', { hwnd: cover.hwnd });
  out.hang.nextStep = shown.ok || shown.error.code; out.hang.nextMs = Date.now() - from;
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
