// Fills a field of a covered or minimized Edge window again and again, with a second window of the same Edge or one of another app in
// front. Each time the field has to hold exactly what was asked, also when it held the same before.
// With "typed" somebody has just typed into the same field of the second Edge window.
//   node fill-again.mjs [same|other] [covered|minimized] [typed]
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, ends, folder, helper, sleep, target, typeIn, until } from './desk.mjs';
const [whose = 'same', state = 'covered', typed] = process.argv.slice(2), heard = [];
const out = { whose, state, rows: [], wrong: 0 }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const html = readFileSync(join(import.meta.dirname, 'target', 'page.html'), 'utf8');
  const server = createServer((q, r) => {
    if (q.url === '/log') { let t = ''; q.on('data', (c) => { t += c; }).on('end', () => { const e = JSON.parse(t); heard.push(`${/\?B/.test(q.headers.referer) ? 'B' : 'A'} ${e.got} ${e.detail ?? ''}`); r.end(); }); return; }
    r.setHeader('content-type', 'text/html'); r.end(html.replace('Ecu Page', `Ecu Fill ${q.url.includes('B') ? 'B' : 'A'}`));
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const open = async (name, x) => {
    const child = spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', [`--user-data-dir=${join(folder, 'edge')}`, '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-background-mode', '--disable-features=msEdgeStartupBoost', `--window-position=${x},480`, '--window-size=520,460', `--app=http://127.0.0.1:${server.address().port}/?${name}`], { stdio: 'ignore' });
    if (name === 'A') ends.push(async () => { await new Promise((r) => spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }).on('exit', r)); server.close(); server.closeAllConnections(); });
    return until(async () => (await desk.ask('test.find', { title: `Ecu Fill ${name}` }))[0], 25_000, 200);
  };
  const a = await open('A', 100); await sleep(1200); const b = whose === 'same' ? await open('B', 160) : await target(desk, 'forms', 'Ecu Fill B', 160, 500); await sleep(1500);
  const window = (await agent.call('list_windows')).structuredContent.windows.find((w) => w.title === 'Ecu Fill A').window;
  const note = /\[(e\d+)\] textbox "Note"/.exec(text(await agent.call('read_window', { window })))?.[1];
  await sleep(2500); // until nobody watches the front because of that read any more, since a window shown from here is no choice the server knows of
  const box = typed && (await desk.ask('ui.read', { hwnd: b.hwnd })).nodes.find((n) => n.name === 'Note').box;
  for (const value of ['abc', 'abc', 'abc', 'defg', 'abc', 'abc', 'defg', 'defg', 'abc', 'defg', 'a longer line of text', 'a longer line of text']) {
    if (state === 'minimized') await agent.call('manage_window', { window, action: 'minimize' });
    await front.ask('front.show', { hwnd: b.hwnd }); await sleep(typed ? 600 : 1300);
    if (typed) { await front.ask('front.input', { hwnd: b.hwnd, steps: [{ click: 'left', at: [(box[0] + box[2]) >> 1, (box[1] + box[3]) >> 1] }] }); await sleep(600); await typeIn(b, 'k'); await sleep(500); }
    if (whose === 'same' && !(await desk.ask('test.window', { hwnd: b.hwnd })).front) throw new Error('the second window was not in front');
    heard.splice(0);
    const said = text(await agent.call('fill', { window, fields: [{ ref: note, value }] })).replace(/\s+/g, ' '); await sleep(500);
    const now = (await desk.ask('ui.read', { hwnd: a.hwnd })).nodes.find((n) => n.name === 'Note')?.value, right = now === value; if (!right) out.wrong++;
    out.rows.push({ value, now, right, said: said.slice(0, 160), bFront: (await desk.ask('test.window', { hwnd: b.hwnd })).front, heardInB: heard.filter((h) => /^B (key|text)/.test(h)), changes: heard.filter((h) => h === 'B deactivated ').length, heard: heard.splice(0).slice(0, 30) });
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
