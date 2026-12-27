// Real mouse and keyboard in Terminal, in a WPF window and in Paint, each covered. What arrived is checked from outside, and a watcher records the front
// and the pointer.
import { spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { done, folder, helper, sleep, target, until, watcher } from './desk.mjs';
const only = process.argv[2];
const out = { terminal: [] };
const desk = helper('front'); await desk.ready;
const mine = [];
try {
  const watch = watcher('real'); await watch.ready();
  const cover = await target(desk, 'forms', 'Ecu Cover', 100, 80);
  spawn('wt.exe', ['-w', 'new', '--title', 'Ecu Terminal', '--suppressApplicationTitle', 'cmd.exe', '/k', `cd /d ${folder}`], { stdio: 'ignore' });
  const term = await until(async () => (await desk.ask('test.find', { title: 'Ecu Terminal' }))[0], 20_000, 200);
  mine.push(term);
  await sleep(1500);
  await desk.ask('front.show', { hwnd: cover.hwnd });
  const front = async () => (await desk.ask('test.window', { hwnd: cover.hwnd })).front;
  out.coverInFront = await front();
  const began = Date.now();
  for (let n = 1; n <= (only ? 0 : 5); n++) {
    const file = join(folder, `made ${n}.txt`), words = `Zoë & 5% "q" ${n}`;
    const r = await desk.request('front.input', { hwnd: term.hwnd, steps: [{ text: `(echo ${words})>"made ${n}.txt"` }, { key: 13 }] });
    const there = await until(() => existsSync(file) && readFileSync(file).length > 3, 3000);
    out.terminal.push({ ok: r.ok, ...(r.result?.input ?? r.error), took: r.took, ran: !!there, front: await front() });
  }
  // WPF takes no messages, so keys, menus, right-clicks and its drawn part need this
  const wpf = await target(desk, 'wpf', 'Ecu Wpf', 200, 160);
  await sleep(500); await desk.ask('front.show', { hwnd: cover.hwnd });
  const nodes = (await desk.ask('ui.read', { hwnd: wpf.hwnd })).nodes;
  const the = (kind, name) => { const n = nodes.find((x) => x.kind === kind && x.name === name); return [(n.box[0] + n.box[2]) >> 1, (n.box[1] + n.box[3]) >> 1]; };
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true }); // it lies over everything, also while the other window has the front
  const row = the('option', 'Row 3'), note = nodes.find((n) => n.name === 'Note').box, draw = [note[0] + 300, row[1] + 60], words = 'Zoë "5%" ünï 🙂';
  const steps = {
    type: [[{ click: 'left', at: the('textbox', 'Note') }, { text: words }], (e) => e.got === 'text' && e.detail.replaceAll("'", '"') === words],
    shortcut: [[{ key: 65, with: [17] }, { key: 46 }], (e) => e.got === 'text' && e.detail === ''],
    drawn: [[{ click: 'left', at: draw }], (e) => e.got === 'canvas-Left'], double: [[{ click: 'left', at: draw, times: 2 }], (e) => e.got === 'canvas-Left'],
    right: [[{ click: 'right', at: row }, { wait: 250 }, { key: 27 }], (e) => e.got === 'context'], wheel: [[{ wheel: [0, -3], at: row }], (e) => e.got === 'scroll'],
    menu: [[{ click: 'left', at: the('menuitem', 'File') }, { wait: 300 }, { key: 40 }, { key: 13 }], (e) => e.got === 'menu'],
  };
  out.wpf = {};
  for (let round = 0; round < (only ? 8 : 3); round++) for (const [name, [todo, wanted]] of Object.entries(steps)) {
    if (only && !only.split(',').includes(name)) continue;
    const from = wpf.got().length;
    const r = await desk.request('front.input', { hwnd: wpf.hwnd, steps: todo });
    await until(() => wpf.got().slice(from).some(wanted), 1200);
    const n = wpf.got().slice(from).filter(wanted).length;
    (out.wpf[name] ??= []).push(`${n}${r.ok ? '' : ` ${JSON.stringify(r.error)}`} away ${r.result?.input.awayMs}${r.result?.input.taken ? '' : ' NOT TAKEN'}${await front() ? '' : ' FRONT LOST'}${n ? '' : ` got ${JSON.stringify(wpf.got().slice(from).map((e) => `${e.got} ${e.detail}`).slice(-4))}`}`);
  }
  out.covered = cover.got().map((e) => e.got).filter((g) => g.startsWith('canvas') || g === 'text' || g === 'key' || g === 'click');
  const { look } = await desk.ask('test.window', { hwnd: wpf.hwnd }); out.leftOnTop = !!(look & 8);
  out.seconds = (Date.now() - began) / 1000;
  const seen = (await watch.stop()).filter((l) => l.t >= began);
  out.front = seen.filter((l) => l.kind === 'front').map((l) => `${l.t - began} ${l.who}`);
  out.pointer = seen.filter((l) => l.kind === 'pointer').length;
} catch (error) { out.error = error.stack; }
for (const w of mine) if (w) await desk.request('test.close', { hwnd: w.hwnd });
await sleep(500);
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
