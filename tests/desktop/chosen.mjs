// A minimized Edge window comes to the front in the middle of a step or right after it. It stays there when somebody brought it, and goes back when
// not. A click in one's own window is about that window as long as something is done in Edge.
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { testEnv } from '../program/fakes.mjs';
import { clickAt, done, helper, page, sleep, target, typing, until } from './desk.mjs';
const env = testEnv().env, trace = env.ECU_TRACE = join(env.ECU_STATE_DIR, 'trace.txt'); mkdirSync(env.ECU_STATE_DIR, { recursive: true });
const out = { cases: [] }, desk = helper('app 0', env), front = helper('front', env); await desk.ready; await front.ready;
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160), p = await page(desk, { size: [500, 400] });
  await until(() => p.got().some((e) => e.got === 'started'), 12_000);
  const [l, t] = (await desk.ask('test.window', { hwnd: cover.hwnd })).rect;
  const one = async (name, wanted, before, wait = 400, afterwards = false) => {
    await front.ask('front.show', { hwnd: cover.hwnd });
    await desk.ask('test.show', { hwnd: p.hwnd, how: 7 }); await sleep(2200);
    let showed; const start = Date.now();
    const bring = async () => {
      await sleep(wait); await before?.(); const began = Date.now();
      showed = front.request('front.show', { hwnd: p.hwnd }).then((r) => `${r.ok ? 'shown' : r.error.code} after ${Date.now() - began} ms`);
    };
    const step = await desk.request('test.unseen', { hwnd: p.hwnd, ms: afterwards ? 500 : wait + 2100 }, afterwards ? undefined : bring); if (afterwards) await bring();
    const said = await showed; await sleep(1800);
    const now = await desk.ask('test.window', { hwnd: p.hwnd }), stayed = now.front && !now.minimized;
    const right = stayed === wanted && (stayed || now.minimized);
    out.cases.push({ name, right, trace: right || !existsSync(trace) ? undefined : readFileSync(trace, 'utf8').split('\n').filter((l) => Number(l.slice(0, 13)) >= start).map((l) => `${l.slice(0, 13) - start}${l.slice(13)}`), stayed, minimized: now.minimized, front: now.front, alpha: now.alpha, step: step.ok || step.error.code, said });
  };
  await one('nobody did anything', false);
  // Right after the window was shown for the step, its app comes forward by itself, and a click in one's own window is about that window
  await one('a click in the own window right away', false, () => clickAt(cover, l + 60, t + 12));
  await one('a click in the own window later, while the step goes on', false, () => clickAt(cover, l + 60, t + 12), 1900);
  // Once nothing is done in the app any more, a click in another window can well have brought it forward
  await one('a click in the own window once the step is over, as on a link', true, () => clickAt(cover, l + 60, t + 12), 600, true);
  await one('told that it is on purpose', true, () => desk.ask('stage.unmind', { hwnd: p.hwnd, stays: true }));
  typing(12, [cover, p]);
  await one('keys only', false);
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
