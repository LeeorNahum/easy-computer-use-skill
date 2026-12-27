// How long after a minimized or covered Edge window shows for a step a press still gets lost: the same press of a row as a bare message, a
// given time after the step says that it is ready.
//   node row.mjs [minimized|covered] [times each] [delays in ms, with commas] [told]
// told: the page tells of each part of a press, which can also change how it behaves
import { cpus } from 'node:os';
import { done, helper, page, sleep, target, until, watcher } from './desk.mjs';
const [how = 'minimized', times = '16', waits = '0,60,130,250', told] = process.argv.slice(2);
const at0 = cpus(), busy = (a, b) => { const sum = (l) => l.reduce((x, c) => { for (const [k, v] of Object.entries(c.times)) { x[0] += v; if (k !== 'idle') x[1] += v; } return x; }, [0, 0]), [p0, q0] = sum(a), [p1, q1] = sum(b); return Math.round(100 * (q1 - q0) / (p1 - p0)); };
const out = { how, told: !!told, delays: {}, misses: [] }, desk = helper(), front = helper('front'); await Promise.all([desk.ready, front.ready]);
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130), p = await page(desk, { size: [500, 400], query: told ? '&mouse=1' : '' });
  await until(() => p.got().some((e) => e.got === 'started'), 12_000); await sleep(500);
  // A window of our own has the front, so nothing is given back to anybody else's
  await front.ask('front.show', { hwnd: cover.hwnd });
  if (how === 'minimized') await desk.ask('test.show', { hwnd: p.hwnd, how: 7 }); else await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  await sleep(900);
  const watch = watcher('row'); await watch.ready(); let at;
  const unseen = async (ms, work) => { let did, ready; const r = await desk.request('test.unseen', { hwnd: p.hwnd, ms }, (e) => { ready = e.ready; did = work(); }); await did; return { ok: r.ok || r.error.code, ready }; };
  await until(async () => { await unseen(300, async () => { at = await desk.ask('test.window', { hwnd: p.hwnd }); }); return at?.page; });
  const spot = [at.page[0] + 60, at.page[1] + 100], delays = waits.split(',').map(Number);
  for (let i = 0; i < Number(times); i++) for (const wait of delays) {
    const from = p.got().length, began = Date.now(); let posted;
    const step = await unseen(wait + 260, async () => { await sleep(wait); posted = Date.now() - began; await desk.ask('test.post', { hwnd: p.hwnd, do: 'left', at: spot }); });
    const got = await until(() => p.got().slice(from).filter((e) => e.got === 'select').length, 500) || 0, moved = watch.now().filter((l) => l.kind === 'front' && l.t >= began).map((l) => `${l.t - began} ${l.who.split('/')[0]}`);
    const s = out.delays[wait] ??= { tries: 0, arrived: 0 }; s.tries++; s.arrived += got === 1;
    if (got === 1 && (out.hits ??= []).length < 4) out.hits.push(p.got().slice(from).map((e) => `${e.t - began} ${e.got} ${e.detail}`));
    if (got !== 1) out.misses.push({ wait, i, got, posted, ...step, moved, page: p.got().slice(from).map((e) => `${e.t - began} ${e.got} ${e.detail}`) });
  }
  out.cpu = busy(at0, cpus()); out.pointer = watch.now().filter((l) => l.kind === 'pointer' || l.kind === 'start').slice(-1).map((l) => [l.x, l.y]);
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
