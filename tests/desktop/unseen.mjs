// The invisible step on a Chromium window that is covered from the start. Posts one thing at a time while the window is
// out of sight, counts what reached the page, and holds the window against how it was. A watcher runs throughout.
//   node unseen.mjs [covered|minimized|maximized] [rounds]
import { done, helper, page, sleep, target, until, watcher } from './desk.mjs';

const [how = 'covered', rounds = '2'] = process.argv.slice(2);
const out = { how, steps: {}, looks: [] };
try {
  const desk = helper(); await desk.ready;
  const watch = watcher('unseen'); await watch.ready();
  const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130);
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  const p = await page(desk, { size: [500, 400], args: how === 'maximized' ? ['--start-maximized'] : [] });
  out.started = !!(await until(() => p.got().some((e) => e.got === 'started'), 12_000));
  await sleep(700);
  if (how !== 'covered') { await desk.ask('test.show', { hwnd: p.hwnd, how: how === 'maximized' ? 3 : 7 }); await sleep(300); if (how === 'maximized') await desk.ask('test.show', { hwnd: p.hwnd, how: 7 }); await sleep(700); }
  const look = async () => { const { title, class: _, page: __, above: ___, below: ____, ...w } = await desk.ask('test.window', { hwnd: p.hwnd }); if (w.minimized) delete w.place; return JSON.stringify(w); };
  // What lies over it, by its kind and whether it is a window of this test
  const over = async () => Promise.all((await desk.ask('test.window', { hwnd: p.hwnd })).above.map(async (hwnd) => { const w = await desk.ask('test.window', { hwnd }); return `${w.class.split('.')[0]}${/^Ecu /.test(w.title) ? ` ${w.title}` : ''}`; }));
  const before = await look();
  out.over = [await over()];
  out.before = JSON.parse(before);
  const began = Date.now(), ready = [];
  // One step out of sight, with the work done meanwhile
  const unseen = async (ms, work) => {
    let result;
    const answer = await desk.request('test.unseen', { hwnd: p.hwnd, ms }, async (e) => { ready.push(e.ready); result = work?.(); });
    if (!answer.ok) { (out.refused ??= []).push(answer.error.code); return; }
    await result; await sleep(60);
    const now = await look();
    if (now !== (out.looks.at(-1) === 'same' ? before : out.looks.at(-1) ?? before)) out.over.push([out.looks.length, ...await over()]);
    out.looks.push(now === before ? 'same' : now);
    return result;
  };
  out.saw = [];
  await unseen(2400, async () => { for (let i = 0; i < 5; i++) { const w = await desk.ask('test.window', { hwnd: p.hwnd }); out.saw.push([Date.now() - began, !!w.page, w.alpha, p.seen().join()]); } });
  out.pageWindow = (await desk.ask('test.window', { hwnd: p.hwnd })).page;
  let at;
  await until(async () => { await unseen(300, async () => { at = await desk.ask('test.window', { hwnd: p.hwnd }); }); return at?.page; });
  const spot = (x, y) => [at.page[0] + x, at.page[1] + y];
  // Each is sent to the app's own window, and to the one Chromium keeps for its page
  const ways = { top: undefined, page: 'Chrome_RenderWidgetHostHWND' };
  const steps = {
    press: [{ do: 'left', at: spot(365, 25) }, (e) => e.got === 'click'], tick: [{ do: 'left', at: spot(327, 59) }, (e) => e.got === 'check'],
    row: [{ do: 'left', at: spot(60, 100) }, (e) => e.got === 'select'], draw: [{ do: 'left', at: spot(300, 150) }, (e) => e.got === 'canvas-Left'],
    wheel: [{ do: 'wheel', at: spot(60, 150), n: -120 }, (e) => e.got === 'scroll'], right: [{ do: 'right', at: spot(60, 100) }, (e) => e.got === 'context'],
    focus: [{ do: 'left', at: spot(80, 30) }], type: [{ do: 'chars', text: 'hello' }, (e) => e.got === 'text'], key: [{ do: 'key', n: 119 }, (e) => e.got === 'key' && e.detail === 'F8'],
  };
  for (let round = 0; round < Number(rounds); round++) for (const [way, to] of Object.entries(ways)) for (const [name, [args, wanted]] of Object.entries(steps)) {
    const from = p.got().length;
    await unseen(330, () => desk.ask(args.do === 'left' ? 'test.post' : 'test.post', { hwnd: p.hwnd, to, ...args }));
    if (!wanted) { await sleep(150); continue; }
    await until(() => p.got().slice(from).some(wanted), 500);
    ((out.steps[way] ??= {})[name] ??= []).push(p.got().slice(from).filter(wanted).length);
  }
  out.readyMs = ready;
  const seen = (await watch.stop()).filter((l) => l.t >= began);
  out.watch = { front: seen.filter((l) => l.kind === 'front').map((l) => `${l.t - began} ${l.who}`), pointer: seen.filter((l) => l.kind === 'pointer').length, windows: seen.filter((l) => l.kind === 'window').map((l) => l.who), end: seen.at(-1) };
  out.seconds = (Date.now() - began) / 1000;
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
