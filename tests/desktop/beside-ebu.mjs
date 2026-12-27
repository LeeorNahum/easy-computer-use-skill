// Downloads and uploads of the installed Easy Browser Use through Chrome's own dialogs, with this program quiet and at work by turns, so
// that the load of the computer is the same for both. One kind of work each time, so a failure can be laid to what was done.
//   node beside-ebu.mjs <terminal|wpf|front|unseen> [seconds] [dialogs]   one run, about a minute, one line of JSON for each transfer
// Without dialogs the transfers go the way 4.0 takes for most pages, which opens no dialog. With dialogs each goes through Chrome's own
// Open or Save As, where both programs share the desktop.
//   node beside-ebu.mjs <terminal|wpf> [seconds] dialogs <0|1|2>   with a third state: this program only reads its window all the while,
// which costs the computer the same and takes neither the front nor the shared lock. The number says which state comes first.
//   node beside-ebu.mjs <terminal|wpf> [seconds] dialogs two       only quiet and typing by turns, and a new tab after each failure, so that no
// failure follows from a picker that an earlier one left open. Each failure says whether a window of ours had the front, which real typing
// has only while it holds the shared lock, between the press in the page and the picker.
// ECU_AGENT_PROGRAM names the program that does the work, when it is to be another build than the one the test looks with.
//   node beside-ebu.mjs sum <log> ...                              counts and times over all runs
import { spawn } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { cpus } from 'node:os';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
const [kind, ...rest] = process.argv.slice(2);
if (kind === 'sum') {
  const all = rest.flatMap((file) => readFileSync(file, 'utf8').split('\n').filter((l) => l.startsWith('{"what"')).map((l) => ({ file: file.split(/[\\/]/).at(-1), ...JSON.parse(l) })));
  const at = (list, part) => list.length ? list.sort((a, b) => a - b)[Math.min(list.length - 1, Math.floor(list.length * part))] : '-';
  const row = (name, those) => { const good = those.filter((x) => x.ok).map((x) => x.ms); return `${name.padEnd(24)} ${String(those.length).padStart(4)} ${String(those.length - good.length).padStart(7)} ${String(at([...good], 0.5)).padStart(8)} ${String(at([...good], 0.9)).padStart(8)} ${String(at(those.map((x) => x.cpu).filter(Number.isFinite), 0.5)).padStart(10)}%`; };
  console.log(`${''.padEnd(24)} runs  failed   middle  90% by (ms)   processor`);
  for (const what of ['download', 'upload', 'save dialog', 'open dialog']) {
    if (!all.some((x) => x.what === what)) continue;
    console.log(row(`${what} quiet`, all.filter((x) => x.what === what && !x.busy)));
    console.log(row(`${what} at work`, all.filter((x) => x.what === what && x.busy && x.busy !== 'read')));
    for (const k of ['read', 'terminal', 'wpf', 'front', 'unseen']) if (all.some((x) => x.what === what && x.busy === k)) console.log(row(`   ${k}`, all.filter((x) => x.what === what && x.busy === k)));
  }
  for (const x of all.filter((one) => !one.ok)) console.log(JSON.stringify(x));
  process.exit(0);
}
const { done, ends, folder, helper, page, sleep, target, until, watcher } = await import('./desk.mjs');
const ebu = join(process.env.LOCALAPPDATA, 'easy-browser-use/app/easy-browser-use.exe'), seconds = Number(rest[0] ?? 60), dialogs = rest[1] === 'dialogs', two = rest[2] === 'two', first = rest[2] === undefined || two ? null : Number(rest[2]);
const load = () => cpus().reduce((x, c) => { for (const [k, v] of Object.entries(c.times)) { x[0] += v; if (k !== 'idle') x[1] += v; } return x; }, [0, 0]);
let files = 0;
const call = (tool, args) => new Promise((r) => {
  const file = join(folder, `args-${files++}.json`), from = Date.now(); writeFileSync(file, JSON.stringify(args));
  const c = spawn(ebu, ['call', tool, '--json', file], { windowsHide: true }); let s = '';
  c.stdout.on('data', (d) => { s += d; }); c.stderr.on('data', (d) => { s += d; }); c.on('exit', (code) => r({ ok: code === 0, from, ms: Date.now() - from, text: s.replace(/\s+/g, ' ').trim() }));
});
try {
  const env = testEnv().env, trace = env.ECU_TRACE = join(env.ECU_STATE_DIR, 'trace.txt');
  const agent = process.env.ECU_AGENT_PROGRAM ? new Client(env, process.env.ECU_AGENT_PROGRAM) : new Client(env), desk = helper(), front = helper('front'); await Promise.all([agent.init(), desk.ready, front.ready]);
  ends.push(() => agent.kill());
  const cover = await target(desk, 'forms', 'Ecu Cover', 700, 380);
  // A window of our own has the front from here on, so nothing is given back to anybody else's
  await front.ask('front.show', { hwnd: cover.hwnd });
  await sleep(300); if (!(await desk.ask('test.window', { hwnd: cover.hwnd })).front) throw new Error('our own window did not get the front, so nothing was run');
  // What this program works in
  let title = 'Ecu Work';
  if (kind === 'terminal') {
    spawn('wt.exe', ['-w', 'new', '--title', title, '--suppressApplicationTitle', 'cmd.exe', '/k', `cd /d ${folder}`], { stdio: 'ignore' });
  } else if (kind === 'unseen') {
    const p = await page(desk, { title, size: [500, 400] }); await until(() => p.got().some((e) => e.got === 'started'), 12_000);
    await desk.ask('test.show', { hwnd: p.hwnd, how: 7 });
  } else await target(desk, 'wpf', title, 260, 180);
  const its = await until(async () => (await agent.call('list_windows')).structuredContent.windows.find((x) => x.title === title), 20_000, 500);
  const coverId = (await agent.call('list_windows')).structuredContent.windows.find((x) => x.title === 'Ecu Cover').window, { window } = its; if (kind === 'terminal') ends.push(() => agent.call('manage_window', { window, action: 'close' }));
  const ref = async (what) => new RegExp(`\\[(e\\d+)\\] ${what}`).exec(text(await agent.call('read_window', { window })))?.[1];
  const note = kind === 'wpf' ? await ref('textbox') : 0, bold = kind === 'unseen' ? await ref('checkbox') : 0;
  let n = 0;
  const work = {
    terminal: () => agent.call('press_key', { window, text: 'rem words of a command ' }).then(() => n % 4 ? 0 : agent.call('press_key', { window, key: 'Escape' })),
    wpf: () => agent.call('press_key', { ref: note, text: 'some words ' }),
    front: () => agent.call('manage_window', { window: n % 2 ? window : coverId, action: 'front' }),
    unseen: () => n % 2 ? agent.call('read_window', { window }) : agent.call('click', { ref: bold }),
  }[kind];
  const reads = () => agent.call('read_window', { window });
  const html = '<title>Ecu Beside</title><button id=s>Save it</button><input type=file id=f aria-label="Pick"><button id=o>Choose one</button><button id=a>Save as</button><iframe id=i src="/frame"></iframe><script>o.onclick=async()=>{fetch("/pressed");const [h]=await showOpenFilePicker();fetch("/picked?"+(await h.getFile()).name)};a.onclick=async()=>{const b=document.createElement("iframe");document.body.append(b);const h=await b.contentWindow.showSaveFilePicker({suggestedName:"c.txt"});const w=await h.createWritable();await w.write("from the page");await w.close()};s.onclick=async()=>{const h=await showSaveFilePicker({suggestedName:"b.txt"});const w=await h.createWritable();await w.write("from the page");await w.close()};f.onchange=()=>fetch("/picked?"+f.files[0].name)</script>';
  let picked = '', pressed = 0;
  const server = createServer((q, r) => { if (q.url.startsWith('/pressed')) pressed ||= Date.now(); if (q.url.startsWith('/picked')) picked = q.url.split('?')[1]; r.setHeader('content-type', 'text/html'); r.end(html); });
  await new Promise((r) => server.listen(0, '127.0.0.1', r)); ends.push(() => { server.close(); server.closeAllConnections(); });
  let tab, save, pick, open, saveAs;
  const openTab = async () => {
    const opened = await call('open_tab', { url: `http://127.0.0.1:${server.address().port}/` }); tab = /\bt\d+\b/.exec(opened.text)?.[0];
    if (!tab) throw new Error(`no tab: ${opened.text.slice(0, 300)}`);
    const read = (await call('read_page', { tab })).text, part = (w) => read.split(/(?=\[e\d+\])/).find((l) => l.includes(`"${w}"`))?.match(/e\d+/)[0];
    [save, pick, open, saveAs] = ['Save it', 'Pick', 'Choose one', 'Save as'].map(part);
    if (!save || !pick || !open) throw new Error(`no refs in ${read.slice(0, 400)}`);
  };
  await openTab();
  ends.push(async () => console.log('its tab closed', (await call('close_tab', { tab })).ok));
  const watch = watcher('ebu'); await watch.ready();
  const began = Date.now();
  for (let round = 0; Date.now() - began < seconds * 1000; round++) {
    // Which comes first changes, so neither always meets what the other left
    const states = first === null ? (round % 2 ? [true, false] : [false, true]) : [0, 1, 2].map((k) => [false, 'read', true][(k + first + round) % 3]);
    for (const busy of states) {
      if (first !== null && Date.now() - began > seconds * 1000) break;
      let on = busy; const did = [], working = (async () => { while (on) { const from = Date.now(); n++; const r = await (busy === 'read' ? reads() : work()); did.push([from, Date.now() - from, r?.isError ? 'failed' : 'ok']); await sleep(150); } })();
      if (busy) await sleep(500);
      for (const what of dialogs ? ['open dialog', ...(process.env.ECU_SAVE_AS ? ['save dialog'] : [])] : ['download', 'upload']) {
        const cpu0 = load();
        const name = `b${files}.txt`, from = join(folder, name); picked = ''; pressed = 0;
        if (/upload|open/.test(what)) writeFileSync(from, 'x');
        const r = what === 'open dialog' ? await call('upload', { tab, ref: open, paths: [from] }) : what === 'save dialog' ? await (async () => { const c = await call('click', { tab, ref: saveAs }), d = await call('download', { tab, folder, filename: name }); return { ...d, from: c.from, ms: c.ms + d.ms, text: `${c.text} THEN ${d.text}` }; })() : what === 'download' ? await call('download', { tab, ref: save, folder, filename: name }) : await call('upload', { tab, ref: pick, paths: [from] });
        // Success is what arrived, not what was said
        const there = /download|save/.test(what) ? await until(() => existsSync(from) && readFileSync(from, 'utf8') === 'from the page', 1000) : await until(() => picked === name, 1000);
        const line = { what, busy: busy === true ? kind : busy, cpu: (([a, b], [c, d]) => Math.round(100 * (d - b) / (c - a)))(cpu0, load()), ok: r.ok && !!there, ms: r.ms, calls: did.length, fronts: watch.now().filter((l) => l.kind === 'front' && l.t >= r.from).length };
        if (!line.ok) Object.assign(line, { said: r.text.slice(0, 300), arrived: !!there, at: new Date(r.from).toISOString().slice(11, 19), ours: did.filter(([t, ms]) => t + ms >= r.from).map(([t, ms, how]) => [t - r.from, ms, how]), whoWasFront: watch.now().filter((l) => l.kind === 'front' && l.t >= r.from).map((l) => [l.t - r.from, l.who]), trace: existsSync(trace) ? readFileSync(trace, 'utf8').split('\n').filter((l) => Number(l.slice(0, 13)) >= r.from) : [] });
        if (!line.ok && two) {
          // When the picker came, from Easy Browser Use's own log, and how long one of our windows had the front until then
          const log = readFileSync(join(process.env.LOCALAPPDATA, 'easy-browser-use/server.log'), 'utf8').slice(-200_000);
          const came = [...log.matchAll(/^(\S+Z) dialog appeared .*"kind":"open"/gm)].map((m) => Date.parse(m[1])).find((t) => t >= (pressed || r.from)), until = came ?? r.from + r.ms;
          const had = watch.now().filter((l) => l.kind === 'front'); let ours = 0;
          had.forEach((l, i) => { if (/HwndWrapper|CASCADIA/.test(l.who)) ours += Math.max(0, Math.min(until, had[i + 1]?.t ?? until) - Math.max(l.t, pressed || r.from)); });
          Object.assign(line, { pressedAfter: pressed ? pressed - r.from : null, pickerAfter: came ? came - r.from : null, oursInFrontMs: pressed ? ours : null });
        }
        console.log(JSON.stringify(line));
        if (!line.ok && two) { await call('close_tab', { tab }); await openTab(); }
      }
      on = false; await working;
    }
  }
} catch (error) { console.log(error.stack); }
await done();
process.exit(0);
