// Keys in a minimized T3 Code. The sidebar's shortcut leaves something that stays, unlike the palette, which can close when the window is
// minimized again.
import { done, pastFirstPage, helper, sleep, t3code, target, until, watcher } from './desk.mjs';
const out = {};
try {
  const desk = helper(); await desk.ready;
  const cover = await target(desk, 'forms', 'Ecu Cover', 40, 40);
  await desk.ask('test.place', { hwnd: cover.hwnd, rect: [0, 0, 1900, 1000] }); await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  const { hwnd } = await t3code(desk);
  const read = async () => (await desk.ask('ui.read', { hwnd })).nodes;
  await pastFirstPage(desk, hwnd);
  const palette = (all) => JSON.stringify(all).includes('Search commands, projects');
  const bar = (all) => all.some((n) => n.name === 'New thread' && n.kind === 'button');
  out.sidebarBefore = bar(await read());
  const watch = watcher('mini'), front = helper('front'); await watch.ready(); await front.ready;
  const state = async () => { const { title, class: _, page: __, above, below, place, ...w } = await desk.ask('test.window', { hwnd }); return w; };
  // Windows can still name a minimized window as the front one, or another can be in front
  for (const [name, first] of [['another in front', cover.hwnd], ['itself still the front one', hwnd]]) {
    await desk.ask('test.show', { hwnd, how: 4 }); await sleep(900);
    await front.ask('front.show', { hwnd: first }); await sleep(300);
    await desk.ask('test.show', { hwnd, how: 7 }); await sleep(900);
    const before = await state(), from = watch.now().length, said = out[name] = { frontBefore: before.front, keys: [] };
    let was = bar(await read());
    for (let n = 0; n < 8; n++) {
      const r = await desk.request('ui.keys', { hwnd, key: 'Control+B' }), now = await until(async () => bar(await read()) !== was, 1500, 200);
      said.keys.push(r.ok ? (now ? 'toggled' : 'no') : r.error.code); was = bar(await read());
    }
    const r = await desk.request('ui.keys', { hwnd, key: 'Control+K' });
    said.palette = [palette(r.result ?? {}), palette(await read())];
    await desk.request('ui.keys', { hwnd, key: 'Escape' });
    const after = await state(); said.window = JSON.stringify({ ...after, front: 0 }) === JSON.stringify({ ...before, front: 0 }) ? 'as before' : after;
    said.frontChanges = watch.now().slice(from).filter((l) => l.kind === 'front').length;
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out));
await done();
process.exit(0);
