// Real keys to a window that is minimized, while another window has the front and while Windows still names the minimized one as the front
// one. Says what arrived, how the window was left, and every change of the front until two seconds after the step.
//   node named.mjs [rounds]
import { done, helper, sleep, target, until, watcher } from './desk.mjs';
const out = {}, desk = helper(), front = helper('front'); await Promise.all([desk.ready, front.ready]);
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130), watch = watcher('named'); await watch.ready();
  const fronts = () => watch.now().filter((l) => l.kind === 'front');
  for (const kind of ['wpf', 'forms']) {
    const w = await target(desk, kind, `Ecu Named ${kind}`, 420, 260); await sleep(600);
    const look = async () => { const s = await desk.ask('test.window', { hwnd: w.hwnd }); return { front: s.front, minimized: s.minimized }; };
    for (const state of ['named', 'behind']) for (let i = 0; i < Number(process.argv[2] ?? 4); i++) {
      await front.ask('front.show', { hwnd: w.hwnd }); await sleep(200);
      await desk.ask('test.show', { hwnd: w.hwnd, how: 7 }); await sleep(250);
      if (state === 'behind') await front.ask('front.show', { hwnd: cover.hwnd });
      await sleep(900);
      const before = await look(), from = w.got().length, moved = fronts().length, began = Date.now();
      const r = await front.request('front.input', { hwnd: w.hwnd, steps: [{ key: 0x77 }] }), took = Date.now() - began;
      const arrived = await until(() => w.got().slice(from).filter((e) => e.got === 'key' && e.detail === 'F8').length, 1200) || 0;
      await sleep(2000);
      (out[`${kind}, ${state}`] ??= []).push({ before, said: r.ok ? r.result.state : r.error.code, arrived, took, after: await look(), fronts: fronts().slice(moved).map((l) => `${l.t - began} ${(l.who.split('/')[1] ?? l.who).replace(/\[.*/, '').slice(0, 20)}`).join(', ') });
    }
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
