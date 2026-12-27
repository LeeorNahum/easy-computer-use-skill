// The random run. It makes up its own cases: one window with everything in it that has made our program slip, moved about between the acts, a
// second window of the same program, a person who clicks and types now and then, and another agent. After every act the whole state of all
// windows, told by the windows themselves, is held against what was asked and what the answer says. The acts are in wild-acts.mjs.
//   node wild.mjs <forms|wpf|page> <seed> [seconds, 60 | steps=N] [only=act,act] [calm | busy] [who=shown,otherAgent] [tell]
//     calm    no person, no other agent and no moved front    busy    one of them in most steps    tell    prints every step
// The same seed makes the same choices as long as every act takes the same way. A fault prints what is needed to understand it, and the run goes on with a new window.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { built, clickAt, done, ends, folder, helper, sleep, typeIn, until } from './desk.mjs';

const [kind = 'forms', seedText = '1', ...more] = process.argv.slice(2), seed = Number(seedText);
const steps = Number(more.find((m) => m.startsWith('steps='))?.slice(6) ?? Infinity), seconds = Number(more.find((m) => /^\d+$/.test(m)) ?? 60);
const only = more.find((m) => m.startsWith('only='))?.slice(5).split(','), calm = more.includes('calm'), busy = more.includes('busy'), whom = more.find((m) => m.startsWith('who='))?.slice(4).split(','), tellAll = more.includes('tell');
const began = Date.now(), over = () => Date.now() - began > seconds * 1000;

// ---------- chance ----------

/** Numbers that are the same for the same seed */
function chance(from) {
  let a = from >>> 0;
  const next = () => { a = (a + 0x6d2b79f5) >>> 0; let t = Math.imul(a ^ (a >>> 15), a | 1); t = (t + Math.imul(t ^ (t >>> 7), t | 61)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  const rand = { int: (n) => Math.floor(next() * n), of: (list) => list[Math.floor(next() * list.length)], chance: (p) => next() < p };
  rand.words = () => Array.from({ length: 1 + rand.int(3) }, () => rand.of(['red', 'Anna', 'll', 'x', '42', 'oslo', 'b-7', 'Tree'])).join(' ');
  rand.weighted = (all) => { let at = next() * all.reduce((sum, one) => sum + one.weight, 0); return all.find((one) => (at -= one.weight) < 0) ?? all.at(-1); };
  return rand;
}

// ---------- the windows ----------

const desk = helper(), front = helper('front');
/** The keys and buttons that are held down, and where the pointer is */
const hands = (() => { const child = spawn(built('Hands'), [], { stdio: ['pipe', 'pipe', 'ignore'] }), asked = []; ends.push(() => child.kill()); child.stdin.on('error', () => {}); createInterface({ input: child.stdout }).on('line', (line) => asked.shift()?.(JSON.parse(line))); return () => new Promise((good) => { asked.push(good); child.stdin.write('\n'); }); })();
/** A window of Wild.exe, which takes orders on its input and answers each with its state */
async function program(what, title, round) {
  const child = spawn(built('Wild'), [what, title, String(round)], { stdio: ['pipe', 'pipe', 'ignore'] }), waits = new Map(); let next = 1;
  ends.push(() => child.kill()); child.stdin.on('error', () => {});
  createInterface({ input: child.stdout }).on('line', (line) => { const said = JSON.parse(line); waits.get(said.id)?.(said); waits.delete(said.id); });
  const order = (...words) => new Promise((good, bad) => { const id = next++, late = setTimeout(() => bad(new Error(`the window did not answer to ${words[0]}`)), 15_000); waits.set(id, (said) => { clearTimeout(late); if (said.error) bad(new Error(`${words}: ${said.error}`)); else good(said.state); }); child.stdin.write(`${[id, ...words].join('\t')}\n`); });
  return { child, order, close: () => child.stdin.end() };
}
/** The same for the two windows of a throwaway Edge, over a small server */
async function pages(title, round) {
  const html = readFileSync(join(import.meta.dirname, 'target', 'wild.html'), 'utf8'), waits = new Map(), listens = {}; let next = 1;
  const server = createServer((q, r) => {
    const at = new URL(q.url, 'http://x');
    if (at.pathname === '/orders') { r.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' }); r.write(':\n\n'); listens[at.searchParams.get('part')] = r; return; }
    if (at.pathname === '/say') { let t = ''; q.on('data', (c) => { t += c; }).on('end', () => { r.end(); const said = JSON.parse(t); waits.get(said.id)?.(said); waits.delete(said.id); }); return; }
    if (at.pathname !== '/') { r.writeHead(404); return r.end(); }
    r.setHeader('content-type', 'text/html'); r.end(html.replace('Ecu Page', at.searchParams.get('part') === 'second' ? `${title} second` : title));
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const profile = join(folder, `edge-${round}`), open = (query, at, size) => spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', [`--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-background-mode', '--disable-features=msEdgeStartupBoost', `--window-position=${at}`, `--window-size=${size}`, `--app=http://127.0.0.1:${server.address().port}/?${query}`], { stdio: 'ignore' });
  const child = open(`seed=${round}`, '750,50', '1120,900');
  const close = async () => { await new Promise((r) => spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }).on('exit', r)); server.close(); server.closeAllConnections(); }; ends.push(close);
  const order = (part) => (...words) => new Promise((good, bad) => { const id = next++, late = setTimeout(() => bad(new Error(`the page did not answer to ${words[0]}`)), 15_000); waits.set(id, (said) => { clearTimeout(late); if (said.error) bad(new Error(`${words}: ${said.error}`)); else good(said.state); }); listens[part].write(`data: ${JSON.stringify([id, ...words])}\n\n`); });
  if (!await until(() => listens.first, 25_000)) throw new Error('the page did not open'); await sleep(600);
  open('part=second', '380,560', '520,340'); if (!await until(() => listens.second, 25_000)) throw new Error('the second page did not open');
  const first = order('first'), second = order('second');
  return { child, order: async (...words) => { const state = await first(...words); return { ...state, second: await second('state') }; }, close };
}

// ---------- one round: a set of windows, and acts until something is wrong or the time is up ----------

const OFF = { tick: ['Agree'], button: ['Pay'], field: ['Locked', 'Shown'] };
/** The drag, which is about the front and the real mouse */
const own = {
  drag: { weight: 2, async pick(w) {
    if (w.minimized && w.rand.chance(0.9)) return null; // it is refused there, rightly
    // A read gives a plain label no reference, and find does. Now and then an older one is taken.
    const name = w.rand.of(['Trash', 'Keep', 'Done']), ref = async (what) => { const old = w.refs.find((r) => r.was.part === 'place' && r.was.name === what); return old && w.rand.chance(0.5) ? old.ref : /\[(e\d+)\][^\n"]*"/.exec(text(await w.call('find', { window: w.window, query: what })).split('\n').find((line) => line.includes(`"${what}"`)) ?? '')?.[1]; };
    const card = await ref('Card'), to = await ref(name); return card && to ? { tool: 'click', args: { ref: card, drag_to: to }, want: (s) => { s.drops[name]++; } } : null;
  } },
};
const file = process.env.ECU_ACTS ? pathToFileURL(process.env.ECU_ACTS).href : './wild-acts.mjs', { acts, expect } = process.env.ECU_ACTS || existsSync(join(import.meta.dirname, 'wild-acts.mjs')) ? await import(file) : { acts: {} };
const table = Object.entries({ ...own, ...acts }).map(([name, act]) => ({ name, weight: 1, ...act })).filter((act) => (!act.kinds || act.kinds.includes(kind)) && (!only || only.includes(act.name)));
const total = { misread: [], menus: {}, order: {}, steps: 0, acts: {}, refusals: {}, done: 0, unsure: 0, refused: 0, faults: [], unsureBy: {}, rounds: 0 };

/** Where two states differ, as [path, before, after]. A list of rows is held together by their keys. */
function differs(a, b, path = '') {
  if (path === 'rows') {
    const keys = (rows) => rows.map((r) => r.key).join(), of = (rows) => Object.fromEntries(rows.map((r) => [r.key, { text: r.text, tick: r.tick }]));
    return [...(keys(a) === keys(b) ? [] : [['rows', keys(a), keys(b)]]), ...a.flatMap((r) => (of(b)[r.key] ? differs(of(a)[r.key], of(b)[r.key], `rows ${r.key}`) : []))];
  }
  if (a && b && typeof a === 'object' && typeof b === 'object') return [...new Set([...Object.keys(a), ...Object.keys(b)])].flatMap((k) => differs(a[k], b[k], path ? `${path} ${k}` : k));
  return a === b ? [] : [[path, a, b]];
}
/** What an answer says of itself: done, unsure or refused */
function said(result) {
  const data = result.structuredContent ?? {}, all = data.fields ?? data.steps ?? [data];
  if (result.isError) return /outcome is unknown|unsure|Part of it was sent|can have (gone|arrived)/i.test(text(result)) ? 'unsure' : 'refused';
  // Of several steps, one that was refused ends them, and those before it have been done
  if (all.some((one) => ['unsure', 'failed'].includes(one.state) || one.asAsked === false)) return 'unsure';
  return 'done';
}
/** The rule every act is held against */
function wrong(before, after, want, says) {
  const now = differs(before, after), show = (all) => all.map(([path, a, b]) => `${path}: ${JSON.stringify(a)} became ${JSON.stringify(b)}`).join('; ');
  if (!want) return [...(now.length ? [`it must not be done, and this changed: ${show(now)}`] : []), ...(says === 'done' ? ['it must not be done, and the answer says done'] : [])];
  if (says === 'refused') return now.length ? [`refused, and this changed all the same: ${show(now)}`] : [];
  const wanted = structuredClone(before); want(wanted);
  if (says === 'done') { const left = differs(wanted, after); return left.length ? [`done, but not as asked. Wanted and got: ${left.map(([path, a, b]) => `${path}: ${JSON.stringify(a)} and ${JSON.stringify(b)}`).join('; ')}`] : []; }
  const meant = new Map(differs(before, wanted).map(([path, , b]) => [path, b]));
  const stray = now.filter(([path, , b]) => !meant.has(path) || !(meant.get(path) === b || (typeof b === 'string' && typeof meant.get(path) === 'string' && meant.get(path).startsWith(b))));
  return stray.length ? [`unsure, and something else changed: ${show(stray)}`] : [];
}

async function round(number) {
  const history = [], close = [];
  try { await play(number, history, close); } catch (error) { console.log(`  ${history.slice(-6).map((h) => JSON.stringify(h)).join('\n  ')}`); throw error; } finally { for (const end of close.reverse()) await end(); await sleep(300); total.rounds++; }
}
async function play(number, history, close) {
  const rand = chance(number * 7919 + 13), title = `Ecu Wild ${kind} ${number}`, env = testEnv({ ECU_HELPER_IDLE_MS: '1500' }).env, trace = env.ECU_TRACE = join(folder, `trace-${number}.txt`), agent = new Client(env), other = new Client(env);
  close.push(() => agent.kill(), () => other.kill()); ends.push(...close); await Promise.all([agent.init(), other.init()]);
  const main = kind === 'page' ? await pages(title, number) : await program(kind, title, number), person = await program('person', `Ecu Person ${number}`, number); close.push(() => main.close(), () => person.close());
  const find = async (name) => { const win = await until(async () => (await desk.ask('test.find', { title: name })).find((w) => w.title === name), 20_000, 150); if (!win) throw new Error(`${name} did not open`); return win; };
  const [first, second, mine] = [await find(title), await find(`${title} second`), await find(`Ecu Person ${number}`)], windows = { first, second, person: mine };
  await sleep(500); await front.ask('front.show', { hwnd: mine.hwnd }); await sleep(900);
  const listed = (await agent.call('list_windows')).structuredContent.windows, window = listed.find((w) => w.title === title).window, secondId = listed.find((w) => w.title === `${title} second`).window;
  const look = async () => { const [state, its] = await Promise.all([main.order('state'), person.order('state')]); return { ...state, person: its }; };
  /** The state once nothing changes any more */
  const settled = async () => { let last = JSON.stringify(await look()); const end = Date.now() + 4000; for (let same = 0; same < 2 && Date.now() < end;) { await sleep(45); const now = JSON.stringify(await look()); same = now === last ? same + 1 : 0; last = now; } return JSON.parse(last); };
  const inFront = async () => { for (const [name, w] of Object.entries(windows)) if ((await desk.ask('test.window', { hwnd: w.hwnd })).front) return name; return 'another'; };

  /** How the windows stand: which of the others lie over each, its place and its look. Then the keys that are held, and the pointer. */
  const stand = async () => {
    const all = {}; for (const [name, one] of Object.entries(windows)) { const now = await desk.ask('test.window', { hwnd: one.hwnd }); all[name] = { place: now.rect.join(), minimized: now.minimized, enabled: now.enabled, look: now.look, seeThrough: now.alpha ?? 255, under: Object.keys(windows).filter((other) => now.above.includes(windows[other].hwnd)).sort().join(' and ') }; }
    const { held, pointer } = await hands(); return { all, held: held.join(), pointer: pointer.join() };
  };

  /** Another program at work on this desktop, and maybe somebody in it. The run gets out of its way at once, and what it saw then says nothing. */
  const alone = (has) => { if (has === 'another') { total.elsewhere = true; throw new Error('a window that is not of this run has the front, so the run ends here'); } };
  const w = { kind, rand, window, second: secondId, refs: [], state: await settled(), step: 0, home: 'person', minimized: false, titleRuns: false };
  Object.defineProperty(w, 'focus', { get: () => w.state.focus });
  w.row = (key) => w.state.rows.find((r) => r.key === key);
  w.call = (tool, args) => agent.call(tool, args);
  w.order = async (...words) => { await main.order(...words); w.state = await look(); };
  w.off = (was) => (was.part === 'row' ? !w.row(was.key) : (OFF[was.part] ?? []).includes(was.name));
  /** Where a control lies in a picture of the window, for `at`. From our helper's own read, which the run does not judge by. */
  w.at = async (name) => {
    const box = (await desk.ask('ui.read', { hwnd: first.hwnd })).nodes.find((n) => n.name === name && n.box)?.box;
    // The picture shows the window without the unseen border around it, as the list of windows does
    const place = (await agent.call('list_windows')).structuredContent.windows.find((one) => one.window === window)?.place; return box && place && [((box[0] + box[2]) >> 1) - place[0], ((box[1] + box[3]) >> 1) - place[1]];
  };

  /** Reads the window and remembers which control each reference stood for. In a row, the text before a control says which row it is in. */
  const read = async () => {
    const state = await look(), lines = text(await agent.call('read_window', { window })).split('\n'), seen = [], named = new Set(); let row = null;
    for (const line of lines) {
      const m = /\[(e\d+)\] (\w+)(?: "([^"]*)")?(.*)/.exec(line); if (!m) continue; named.add(m[1]); const [, ref, type, name = '', rest] = m, value = /\(value "([^"]*)"/.exec(rest)?.[1] ?? '';
      let was = null;
      if (type === 'textbox' && name === 'Text') { const fits = state.rows.filter((r) => r.text === value); row = fits.length === 1 ? fits[0].key : null; if (row) was = { part: 'row', key: row, of: 'Text' }; }
      else if ((name === 'Tick' && type === 'checkbox') || (name === 'Delete' && type === 'button')) { if (row) was = { part: 'row', key: row, of: name }; }
      else if ((type === 'textbox' || type === 'document') && name in state.fields) was = { part: 'field', name };
      else if (type === 'checkbox' && name in state.ticks) was = { part: 'tick', name };
      else if (type === 'button' && name in state.clicks) was = { part: 'button', name };
      else if (type === 'option' && /^Bill \d$/.test(name)) was = { part: 'option', name };
      else if (type === 'radio' && ['Red', 'Green'].includes(name)) was = { part: 'choice', name };
      else if (type === 'checkbox' && name === 'Send') was = { part: 'send', name };
      else if (type === 'option' && ['Rose', 'Teal', 'Plum'].includes(name)) was = { part: 'color', name };
      else if (type === 'textbox' && name === 'Phone') was = { part: 'phone', name };
      else if (name === 'Card' || name in state.drops) was = { part: 'place', name };
      if (was && !seen.some((s) => JSON.stringify(s.was) === JSON.stringify(was))) seen.push({ ref, was, read: w.step });
    }
    // What the read says of the plain things is held against the window, when nothing has changed meanwhile
    if (JSON.stringify(plain(await look())) === JSON.stringify(plain(state))) for (const line of lines) {
      const m = /\[(e\d+)\] (\w+) "([^"]*)"(?: \((.*)\))?/.exec(line); if (!m) continue; const [, , type, name, rest = ''] = m, wrongly = (is) => total.misread.push(`step ${w.step}, ${type} ${name}: read "${rest}", and it is ${JSON.stringify(is)}`);
      if (type === 'checkbox' && name in state.ticks && /unchecked/.test(rest) === state.ticks[name]) wrongly(state.ticks[name]);
      if (type === 'textbox' && name in state.fields && name !== 'Document' && !/value "[^"]*…/.test(rest) && (/value "([^"]*)"/.exec(rest)?.[1] ?? '') !== state.fields[name].replace(/\s+/g, ' ').trim() && !/["\\]/.test(state.fields[name])) wrongly(state.fields[name]);
      if (type === 'option' && /^Bill/.test(name) && /selected/.test(rest) !== (state.chosen === name)) wrongly(state.chosen);
      if (type === 'radio' && ['Red', 'Green'].includes(name) && /(?<!un)(?:checked|selected)/.test(rest) !== (state.more.choice === name)) wrongly(state.more.choice);
    }
    // Some of the older ones are kept, to be used when the window has changed. One that this read names stands for what it says there now.
    w.refs = [...seen, ...w.refs.filter((r) => !named.has(r.ref) && w.step - r.read < 12)].map((r) => ({ ...r, get age() { return w.step - this.read; } }));
  };
  const moves = {
    sort: () => main.order('sort'), shuffle: () => main.order('shuffle', 1 + rand.int(9999)), remove: () => { const r = rand.of(w.state.rows); return r && main.order('remove', r.key); }, insert: () => main.order('insert', rand.int(10), `N${w.step}`, rand.chance(0.3) ? rand.of(w.state.rows)?.text ?? 'Item' : `New ${w.step}`),
    scroll: () => main.order('scroll', rand.int(33)), renew: () => main.order('renew'), focus: () => main.order('focus', rand.of(['', '', 'Name', 'City', 'Document', 'Four next'])), title: () => { w.titleRuns = !w.titleRuns; return main.order('title', w.titleRuns ? 'on' : 'off'); }, clock: () => main.order('clock', rand.of(['on', 'off'])), bar: () => main.order('bar', rand.of(['on', 'on', 'off'])),
    idle: () => sleep(3200), minimize: async () => { w.minimized = !w.minimized; await agent.call('manage_window', { window, action: w.minimized ? 'minimize' : 'restore' }); },
  };
  /** What somebody else does while the act runs. It tells each thing right after it went out: what that changes, and which window the front is with. */
  const meanwhile = {
    personClicks: async (did) => { await clickAt(mine, mine.rect[0] + 300, mine.rect[1] + 700); did('person', (s) => { s.person.clicks++; }); },
    personTypes: async (did) => { await clickAt(mine, mine.rect[0] + 600, mine.rect[1] + 100); did('person', (s) => { s.person.clicks++; }); await sleep(80); for (const letter of 'abcabc') { await typeIn(mine, letter); did('person', (s) => { s.person.text += letter; }); } },
    personGoesToSecond: async (did) => { await clickAt(second, second.rect[0] + 200, second.rect[1] + 270); did('second', () => {}); },
    otherAgent: async (did) => { const ref = /\[(e\d+)\] button "Save"/.exec(text(await other.call('find', { window: secondId, query: 'Save' })))?.[1]; if (!(await other.call('click', { ref })).isError) did(null, (s) => { s.second.clicks.Save++; }); },
    // A second agent in the very same window
    sameWindow: async (did) => { const ref = /\[(e\d+)\] button "Plain"/.exec(text(await other.call('find', { window, query: 'Plain' })))?.[1]; if (!(await other.call('click', { ref })).isError) did(null, (s) => { s.clicks.Plain++; }); },
    // A menu of the person's is open while the act runs
    personMenu: async (did) => { await clickAt(mine, mine.rect[0] + 728, mine.rect[1] + 64); did('person', () => {}); },
    shown: async (did) => { if ((await other.call('manage_window', { window: secondId, action: 'front' })).structuredContent?.front) did('second', () => {}); },
  };

  const spent = total.spent ??= {}, timed = async (name, work) => { const from = Date.now(); try { return await work(); } finally { spent[name] = (spent[name] ?? 0) + Date.now() - from; } };
  // What somebody else has done is not the act's doing. The focus belongs to the window and may go with any act.
  const plain = ({ focus, caret, drags, ...s }) => { const { keyboard, menu, ...its } = s.person; return structuredClone({ ...s, person: its }); };
  // The step in which the list last showed other rows, or the same ones elsewhere
  let faults = 0, last = null, listMoved = 0;
  const fault = (log, act, found, start) => {
    faults++; log.wrong = found; log.windows = Object.fromEntries(Object.entries(windows).map(([name, one]) => [name, one.hwnd])); if (existsSync(trace)) log.trace = readFileSync(trace, 'utf8').split('\n').filter((l) => Number(l.slice(0, 13)) >= start).map((l) => `${l.slice(0, 13) - start}${l.slice(13)}`).slice(0, 40);
    total.faults.push({ kind, seed: number, step: log.step, act, wrong: found }); console.log(`FAULT ${kind}, seed ${number}, step ${log.step}, ${act}\n  ${found.join('\n  ')}\n  ${history.slice(-5).map((h) => JSON.stringify(h)).join('\n  ')}`);
  };
  /** Looks once more at what the last act left: at once for the state, and when a second has gone by for the front */
  const later = async (what) => {
    if (!last || faults) return; const { log, act, start, ended, home, state } = last, found = [];
    if (what === 'state') { const moved = differs(state, plain(await look())); if (moved.length) found.push(`a while after the act this changed: ${moved.map(([path, a, b]) => `${path}: ${JSON.stringify(a)} became ${JSON.stringify(b)}`).join('; ')}`); }
    else {
      last = null; if (calm || !home || home === 'another') return; await sleep(Math.max(0, 900 - (Date.now() - ended))); const has = await inFront(); alone(has);
      if (has !== home) found.push(`a while later the front is with ${has} and belongs to ${home}`); else if (has === 'person' && !(await look()).person.keyboard) found.push('a while later the person has the front, and their field has lost the keyboard');
    }
    if (found.length) { last = null; fault(log, act, found, start); }
  };
  await read();
  while (!faults && !over() && total.steps < steps) {
    const log = { step: ++w.step }; history.push(log);
    await timed('later', () => later('state')); if (faults) break;
    if (w.minimized && rand.chance(0.4)) await moves.minimize();
    if (w.step > 1) { log.moved = []; for (let n = rand.int(3); n > 0; n--) { const name = rand.of(Object.keys(moves)); if (name === 'idle' && rand.chance(0.7)) continue; log.moved.push(name); if (['sort', 'shuffle', 'remove', 'insert', 'scroll', 'renew'].includes(name)) listMoved = w.step; await timed(name === 'idle' ? 'idle' : 'moves', async () => { await moves[name](); w.state = await look(); }); } }
    if (rand.chance(0.55) || !w.refs.length) { await timed('read', read); log.read = true; }
    await timed('later', () => later('front')); if (faults) break;
    if (!calm && w.home !== 'person' && rand.chance(0.6)) { await timed('back', async () => { await sleep(1700); await front.ask('front.show', { hwnd: mine.hwnd }); w.home = 'person'; log.back = true; await sleep(300); }); }
    // An act that does not fit now gives way to another one
    let before, act, chosen = null; for (let tries = 0; !chosen && tries < 12; tries++) { before = w.state = await timed('before', settled); act = rand.weighted(table); chosen = await timed('pick', () => act.pick(w)); }
    if (!chosen) { history.pop(); await read(); continue; }
    const refs = w.refs.map((one) => ({ ref: one.ref, was: one.was, age: one.age })), gone = new Set(refs.filter((one) => w.off(one.was)).map((one) => JSON.stringify(one.was))), off = (was) => gone.has(JSON.stringify(was));
    total.steps++; total.acts[act.name] = (total.acts[act.name] ?? 0) + 1; const on = w.refs.find((r) => r.ref === chosen.args.ref);
    Object.assign(log, { act: act.name, tool: chosen.tool, args: chosen.args, on: on?.was, age: on?.age });
    // Somebody else is at work in a quarter of the steps, or in most of them
    const who = !calm && rand.chance(busy ? 0.8 : 0.25) ? rand.of(whom ?? Object.keys(meanwhile)) : null, wait = who === 'personMenu' ? 0 : rand.chance(0.3) ? rand.int(40) : rand.int(500), frontBefore = calm ? null : await inFront(); alone(frontBefore);
    const stood = await timed('stand', stand), start = Date.now(), went = { home: null, wants: [] }, did = (home, want) => { went.home = home ?? went.home; went.wants.push(want); };
    const [result] = await timed('act', () => Promise.all([(async () => { if (who === 'personMenu') { await meanwhile[who](did).catch((error) => { log.notPlayed = error.message; }); await sleep(250); log.menu = (await look()).person.menu; } return agent.call(chosen.tool, chosen.args); })(), who && who !== 'personMenu' && (async () => { await sleep(wait); await meanwhile[who](did).catch((error) => { log.notPlayed = error.message; }); })()]));
    if (chosen.field && !result.isError) w.last = chosen.field;
    const ended = Date.now(), says = said(result), after = await timed('after', settled); w.state = after; total[says]++;
    // A refusal is right when the thing is gone or disabled, or the act must not be done. Any other costs an agent a call, though it is safe.
    if (says === 'refused') {
      const named = [chosen.args.ref, chosen.args.drag_to, ...(chosen.args.fields ?? []).map((f) => f.ref), ...(chosen.args.steps ?? []).map((f) => f.ref)].filter(Boolean).map((ref) => refs.find((one) => one.ref === ref)).filter(Boolean), code = /[A-Z]{2,}_[A-Z_]+/.exec(text(result))?.[0] ?? 'other';
      const right = chosen.want === null || named.some((one) => off(one.was) || (one.was.part === 'row' && w.step - one.age < listMoved)); const kept = total.refusals[right ? 'right' : 'could'] ??= {}, name = `${act.name} ${code}${right ? '' : ` ${named.some((one) => one.age > 0) ? 'old' : 'fresh'}${w.minimized ? ' minimized' : ''}`}`; kept[name] = (kept[name] ?? 0) + 1;
      if (!right && total.refused < 400) console.log(`REFUSED ${kind}, seed ${number}, step ${w.step}, ${act.name}: moved ${log.moved ?? ''} | age ${named.map((one) => one.age)} | ${text(result).replace(/\s+/g, ' ').slice(0, 300)}`);
    }
    if (says === 'unsure') total.unsureBy[act.name] = (total.unsureBy[act.name] ?? 0) + 1;
    Object.assign(log, { says, answer: text(result).replace(/\s+/g, ' ').slice(0, 420), ...(who && { meanwhile: `${who} after ${wait} ms` }) });
    if (act.name === 'wheel' || JSON.stringify(before.rows.map((one) => one.key)) !== JSON.stringify(after.rows.map((one) => one.key))) listMoved = w.step + 0.5;
    const base = plain(before), now = plain(after); went.wants.forEach((want) => want(base));
    const found = chosen.judge ? [chosen.judge(base, now, result)].flat().filter(Boolean) : wrong(base, now, chosen.want, says);
    if (expect) found.push(...(expect({ ...chosen, name: act.name, who }, result, base, now) ?? []));
    // The front at once. Whatever comes late is looked for before the next act.
    let home = null;
    if (!calm) {
      home = went.home ?? (frontBefore === 'first' ? null : frontBefore); const has = await timed('front', async () => { await sleep(100); return inFront(); }); alone(has);
      if (home && home !== 'another' && has !== home) { found.push(`the front is with ${has} and belongs to ${home}`); }
      if (home) w.home = home;
      // Whoever has the front back has to be able to go on typing
      if (has === 'person' && !(await look()).person.keyboard) found.push('the person has the front, and their field has lost the keyboard');
    }
    // Whether the act has closed the person's menu is counted. Where an app needs the front it does, and the notes say so.
    if (log.menu) { const kept = total.menus[act.name + (chosen.args.real ? ' real' : '')] ??= { open: 0, closed: 0 }; kept[(await look()).person.menu ? 'open' : 'closed']++; }
    if (who === 'personMenu') await person.order('shut');
    // The windows, the keys and the pointer are as they were. What comes a moment late counts too.
    if (!calm && w.home === 'person') {
      const lies = (now) => !who && differs(stood.all, now.all).some(([path]) => path.endsWith('under'));
      const same = (now) => { const gone = differs(stood.all, now.all).filter(([path]) => !path.endsWith('under')).map(([path, a, b]) => `${path}: "${a}" became "${b}"`); if (now.held) gone.push(`held down: ${now.held}`); if (!who && now.pointer !== stood.pointer) gone.push(`the pointer went from ${stood.pointer} to ${now.pointer}`); return gone; };
      const left = await timed('stand', async () => { let gone = same(await stand()); for (const end = Date.now() + 2500; gone.length && Date.now() < end;) { await sleep(100); gone = same(await stand()); } return gone; });
      // An agent's window that stays over another one is known, and counted
      if (lies(await stand())) total.order[act.name] = (total.order[act.name] ?? 0) + 1;
      if (left.length) found.push(`the windows stand otherwise: ${left.join('; ')}`);
    }
    // What the answer says a field holds
    for (const one of result.structuredContent?.fields ?? []) {
      const name = /\] \w+ "([^"]*)"/.exec(one.control ?? '')?.[1], says = /^value "([\s\S]*)"$/.exec((one.now ?? []).find((x) => /^value /.test(x)) ?? '')?.[1], is = after.fields[name];
      if (says !== undefined && is !== undefined && !who && !['Hand', 'Late', 'Four', 'Liar'].includes(name) && !/[…"\\]/.test(says + is) && is.replace(/\s+/g, ' ').trim() !== says.replace(/\s+/g, ' ').trim()) found.push(`the answer says that ${name} holds "${says}", and it holds "${is}"`);
    }
    if (tellAll) console.log(JSON.stringify(log));
    if (found.length && act.name === 'drag') log.drag = after.drags?.map((d) => `${d.at - start} ${d.what}${d.times > 1 ? ` x${d.times}` : ''}`);
    if (found.length) fault(log, act.name, found, start); else last = { log, act: act.name, start, ended, home, state: now };
  }
  await later('state'); await later('front');
}

await Promise.all([desk.ready, front.ready]);
let number = seed;
while (!over() && total.steps < steps && !total.elsewhere) { try { await round(number); } catch (error) { console.log(`STOPPED ${kind}, seed ${number}: ${error.stack}`); if (total.elsewhere) break; total.stopped = (total.stopped ?? 0) + 1; if (total.stopped > 2) break; } number += 1000; }
const { faults, ...counts } = total, kinds = {}; for (const f of faults) for (const one of f.wrong) { const name = `${f.act}: ${one.replace(/["\d].*/, '').slice(0, 70)}`; kinds[name] = (kinds[name] ?? 0) + 1; }
console.log(`END ${JSON.stringify({ kind, seed, seconds: Math.round((Date.now() - began) / 1000), ...counts, faults: faults.length, kinds })}`);
await done();
process.exit(0);
