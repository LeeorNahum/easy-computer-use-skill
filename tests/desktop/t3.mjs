// Shortcuts and text in the real T3 Code, out of sight: a copy with a home of its own, opened behind another window. Each step is checked by reading
// the window again. Nothing is sent to an agent.
import { done, helper, sleep, t3code, target, until, watcher } from './desk.mjs';
const out = { steps: [] };
try {
  const desk = helper(); await desk.ready;
  const watch = watcher('t3'); await watch.ready();
  const cover = await target(desk, 'forms', 'Ecu Cover', 40, 40);
  await desk.ask('test.place', { hwnd: cover.hwnd, rect: [0, 0, 1900, 1000] });
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  const { hwnd } = await t3code(desk);
  const read = async () => (await desk.ask('ui.read', { hwnd })).nodes;
  const find = (test, ms = 12_000) => until(async () => (await read().catch(() => [])).find(test), ms, 300);
  const look = async () => { const { title, class: _, page: __, above: ___, below: ____, ...w } = await desk.ask('test.window', { hwnd }); if (w.minimized) delete w.place; return JSON.stringify(w); };
  const began = Date.now();
  let before;
  const step = async (name, op, params, check) => {
    const r = await desk.request(op, { hwnd, ...params });
    const seen = check ? await until(async () => check(await read()), 3000, 250) : undefined;
    out.steps.push([name, r.ok ? r.result.state ?? 'sent' : r.error, `${r.took} ms`, seen === undefined ? '' : seen ? 'seen' : 'NOT SEEN', await look() === before ? 'as before' : await look()]);
  };
  const middle = (n) => [(n.box[0] + n.box[2]) >> 1, (n.box[1] + n.box[3]) >> 1];
  const start = await find((n) => n.name === 'Start without an agent', 25_000);
  before = await look();
  await step('press Start without an agent (UIA)', 'ui.act', { target: start, do: 'press' }, (all) => !all.some((n) => n.name === 'Start without an agent'));
  await sleep(1200);
  let all = await read();
  const press = async (name) => { const n = all.find((x) => x.name === name); await step(`press ${name} (UIA)`, 'ui.act', { target: n, do: 'press' }, (now) => !now.some((x) => x.name === name)); await sleep(700); all = await read(); };
  if (all.some((n) => n.name === 'Start without a project')) await press('Start without a project');
  out.fields = all.filter((n) => n.can?.includes('set') || n.kind === 'textbox').map((n) => `${n.kind} ${n.name} ${n.can.join('/')}`);
  const holds = (words) => (now) => now.some((n) => `${n.name} ${n.value}`.includes(words));
  for (const field of all.filter((n) => n.can?.includes('set') || n.kind === 'textbox').slice(0, 3)) {
    const words = `Test ${field.name?.slice(0, 9)}`;
    await step(`click ${field.name} (message)`, 'ui.post', { do: 'click', at: middle(field) });
    await step('type (message)', 'ui.post', { do: 'type', text: words }, holds(words));
    await step('Control+A (message)', 'ui.post', { do: 'key', key: 'Control+A' });
    await step('Delete (message)', 'ui.post', { do: 'key', key: 'Delete' }, (now) => !holds(words)(now));
  }
  all = await read();
  const link = all.find((n) => n.name === 'T3 Code home');
  if (link) { await step('right-click a link (message)', 'ui.post', { do: 'click', button: 'right', at: middle(link) }); await sleep(300); out.menu = (await watch.now()).filter((l) => l.kind === 'window').slice(-3).map((l) => l.who); await step('Escape', 'ui.post', { do: 'key', key: 'Escape' }); }
  await step('Control+K (message)', 'ui.post', { do: 'key', key: 'Control+K' }, (now) => now.length !== all.length);
  out.palette = (await read()).filter((n) => ['textbox', 'combobox', 'option'].includes(n.kind)).map((n) => `${n.kind} ${n.name}`).slice(0, 12);
  await step('Escape (message)', 'ui.post', { do: 'key', key: 'Escape' });
  await desk.ask('test.show', { hwnd, how: 7 }); await sleep(800); before = await look();
  await step('minimized: Control+K', 'ui.post', { do: 'key', key: 'Control+K' }, (now) => now.length !== all.length);
  await step('minimized: Escape', 'ui.post', { do: 'key', key: 'Escape' });
  const log = (await watch.stop()).filter((l) => l.t >= began);
  out.watch = { front: log.filter((l) => l.kind === 'front').map((l) => `${l.t - began} ${l.who}`), pointer: log.filter((l) => l.kind === 'pointer').length, windows: log.filter((l) => l.kind === 'window').map((l) => l.who) };
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
