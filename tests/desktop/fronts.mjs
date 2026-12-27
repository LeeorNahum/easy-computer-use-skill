// Who has the front after each way of acting in a window that a person is not at. The person's window is one of the same app or of another
// one, and the window worked in is covered or minimized. It has to have the front again within a moment, and keep it.
//   node fronts.mjs <edge|wpf|forms> [same|other] [ways, with commas]
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, ends, folder, helper, sleep, target, until, watcher } from './desk.mjs';
const [kind = 'edge', whose = 'same', only] = process.argv.slice(2);
const env = testEnv().env, trace = env.ECU_TRACE = join(env.ECU_STATE_DIR, 'trace.txt');
const heard = [], out = { kind, whose, rows: [], wrong: 0 }, desk = helper(), front = helper('front'), agent = new Client(env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  let a, b;
  if (kind === 'edge') {
    const html = readFileSync(join(import.meta.dirname, 'target', 'page.html'), 'utf8');
    const server = createServer((q, r) => { if (q.url === '/log') { let t = ''; q.on('data', (c) => { t += c; }).on('end', () => { if (!/\?B/.test(q.headers.referer)) heard.push(JSON.parse(t)); r.end(); }); return; } r.setHeader('content-type', 'text/html'); r.end(html.replace('Ecu Page', `Ecu Front ${q.url.includes('B') ? 'B' : 'A'}`)); });
    await new Promise((r) => server.listen(0, '127.0.0.1', r));
    const open = async (name, x) => {
      const child = spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', [`--user-data-dir=${join(folder, 'edge')}`, '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-background-mode', '--disable-features=msEdgeStartupBoost', `--window-position=${x},80`, '--window-size=520,460', `--app=http://127.0.0.1:${server.address().port}/?${name}`], { stdio: 'ignore' });
      if (name === 'A') ends.push(async () => { await new Promise((r) => spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }).on('exit', r)); server.close(); server.closeAllConnections(); });
      return until(async () => (await desk.ask('test.find', { title: `Ecu Front ${name}` }))[0], 25_000, 200);
    };
    a = await open('A', 100); await sleep(1200); if (whose === 'same') b = await open('B', 160);
  } else {
    a = await target(desk, whose === 'same' ? `${kind}2` : kind, 'Ecu Front A', 100, 80);
    if (whose === 'same') b = await until(async () => (await desk.ask('test.find', { title: 'Second Ecu Front A' }))[0], 5000, 100);
  }
  b ??= await target(desk, 'forms', 'Ecu Front B', 160, 120);
  if (!a || !b) throw new Error('a window did not open'); await sleep(1500);
  const got = () => (kind === 'edge' ? heard : a.got());
  out.oneProcess = a.pid === b.pid;
  // Before the agent does anything: a window that comes forward by itself where an agent has just worked is sent back
  await front.ask('front.show', { hwnd: b.hwnd }); await sleep(400);
  const window = (await agent.call('list_windows')).structuredContent.windows.find((w) => w.title === 'Ecu Front A').window;
  const read = text(await agent.call('read_window', { window })), ref = (what) => new RegExp(`\\[(e\\d+)\\] ${what}`).exec(read)?.[1];
  const note = ref('textbox "Note"'), save = ref('button "Save"'), bold = ref('checkbox "Bold"'), rows = { covered: ref('option "Row 2"'), minimized: ref('option "Row 3"') };
  const ways = {
    press: ['click', { ref: save }], tick: ['click', { ref: bold }], row: ['click', {}], right: ['click', { ref: save, button: 'right' }], key: ['press_key', { ref: note, key: 'Home' }], text: ['press_key', { ref: note, text: 'x' }],
    keyOnButton: ['press_key', { ref: save, key: 'F8' }], fill: ['fill', { window, fields: [{ ref: note, value: 'abc' }] }], scroll: ['scroll', { window, direction: 'down' }], realClick: ['click', { ref: save, real: true }], realText: ['press_key', { ref: note, text: 'y', real: true }],
  };
  // What has to come of each in the window it was meant for. That a menu opened is for the front-menu test to say.
  // A page hears the key that asks whether all was taken, too, and names it Unidentified.
  const last = (name) => (events) => events.filter((e) => e.got === name && e.detail !== 'Unidentified').at(-1)?.detail ?? '';
  const comes = {
    press: (e) => /Save/.test(last('click')(e)), tick: (e) => e.filter((x) => x.got === 'check').length === 1, row: (e) => e.some((x) => x.got === 'select'), key: (e) => kind !== 'edge' || last('key')(e) === 'Home', text: (e) => /x/.test(last('text')(e)),
    keyOnButton: (e) => kind !== 'edge' || last('key')(e) === 'F8', fill: (e) => last('text')(e) === 'abc', scroll: (e) => e.some((x) => x.got === 'scroll'), realClick: (e) => /Save/.test(last('click')(e)), realText: (e) => /y/.test(last('text')(e)),
  };
  const watch = watcher('fronts'); await watch.ready();
  const has = async () => { const [x, y] = await Promise.all([b, a].map((w) => desk.ask('test.window', { hwnd: w.hwnd }))); return x.front ? 'home' : y.front ? 'ITS OWN' : 'another'; };
  // Another row each time, since a list tells nothing of one that is chosen already
  for (const state of ['covered', 'minimized']) for (const [way, [tool, given]] of Object.entries(ways).filter(([way]) => !only || only.split(',').includes(way))) {
    const args = way === 'row' ? { ref: rows[state] } : given;
    if (state === 'minimized') await agent.call('manage_window', { window, action: 'minimize' });
    await front.ask('front.show', { hwnd: b.hwnd }); await sleep(way.startsWith('real') ? 900 : 350);
    const had = got().length, from = Date.now(), before = await has(), said = text(await agent.call(tool, args)).replace(/\s+/g, ' '), seen = [];
    for (const wait of [0, 500, 800]) { await sleep(wait); seen.push(await has()); }
    // A menu or the like that the click opened has the front until it is closed
    const came = got().slice(had).sort((x, y) => (x.at ?? x.t ?? 0) - (y.at ?? y.t ?? 0)).map(({ got: name, detail }) => ({ got: name, detail: String(detail ?? '') })), arrived = !comes[way] || !!comes[way](came);
    const right = arrived && before === 'home' && seen[1] === 'home' && seen[2] === 'home', told = /came to the front|front/.test(said);
    if (!right) { out.wrong++; out.rows.push({ state, way, arrived, before, seen, came: came.map((e) => `${e.got} ${e.detail}`).slice(0, 12), told, said: said.slice(0, 120), fronts: watch.now().filter((l) => l.kind === 'front' && l.t >= from).map((l) => `${l.t - from} ${l.who.replace(/\[.*/, '')}`), trace: existsSync(trace) ? readFileSync(trace, 'utf8').split('\n').filter((l) => Number(l.slice(0, 13)) >= from).map((l) => `${l.slice(0, 13) - from}${l.slice(13)}`) : [] }); }
    if (way === 'right') await agent.call('press_key', { window, key: 'Escape' });
    if (state === 'minimized') await agent.call('manage_window', { window, action: 'restore' });
  }
  out.tried = Object.keys(ways).length * 2;
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
