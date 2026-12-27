// Space on a checkbox by its reference in a minimized Edge window, which has Edge ask for the front by itself. Each round says who had
// the front when, which keys programs sent, and how the window was left.
//   node taken.mjs [rounds] [typing]    typing: keys come in all the while, as when somebody types elsewhere
import { Client, testEnv, text } from '../program/fakes.mjs';
import { existsSync, readFileSync } from 'node:fs';
import { done, helper, page, sleep, target, typing, until, watcher } from './desk.mjs';
const env = testEnv().env, trace = env.ECU_TRACE = `${env.ECU_STATE_DIR}/trace.txt`;
const out = { rounds: [] }, agent = new Client(env); await agent.init();
const desk = helper(), front = helper('front'); await desk.ready; await front.ready;
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160), p = await page(desk, { size: [500, 400] });
  await until(() => p.got().some((e) => e.got === 'started'), 12_000);
  const watch = watcher('taken'); await watch.ready();
  if (process.argv[3] === 'typing') typing(80, [cover, p]);
  for (let i = 0; i < Number(process.argv[2] ?? 6); i++) {
    await front.ask('front.show', { hwnd: cover.hwnd });
    await desk.ask('test.show', { hwnd: p.hwnd, how: 7 }); await sleep(900);
    const window = (await agent.call('list_windows')).structuredContent.windows.find((x) => x.title === 'Ecu Page').window;
    const logged = watch.now().length, reading = Date.now(), ref = text(await agent.call('read_window', { window })).match(/\[(e\d+)\] checkbox/)?.[1];
    const read = Date.now() - reading, afterRead = (await desk.ask('test.window', { hwnd: p.hwnd })).minimized, came = p.got().length, began = Date.now();
    const said = text(await agent.call('press_key', { ref, key: 'Space' })).replace(/\s+/g, ' ').slice(0, 170), took = Date.now() - began;
    await sleep(1800);
    const now = await desk.ask('test.window', { hwnd: p.hwnd });
    out.rounds.push({
      read, afterRead, took, arrived: p.got().slice(came).filter((e) => e.got === 'check').length, minimized: now.minimized, front: now.front, said,
      log: watch.now().slice(logged).filter((l) => l.kind === 'front' || l.kind === 'sent').map((l) => `${l.t - reading} ${l.who?.split('/')[0] ?? l.key}`).filter((l) => !/mark/.test(l)).join(', '),
      trace: existsSync(trace) ? readFileSync(trace, 'utf8').split('\n').filter((l) => Number(l.slice(0, 13)) >= reading).map((l) => `${l.slice(0, 13) - reading}${l.slice(13)}`) : [],
    });
  }
} catch (error) { out.error = error.stack; }
agent.kill();
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
