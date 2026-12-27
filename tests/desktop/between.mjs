// Somebody clicks into the second window of an Edge while text is posted into its first. The text stops, the answer says that part of it can
// have arrived, nothing of it goes to their window, and their window keeps the front.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { clickAt, done, ends, folder, helper, sleep, target, until } from './desk.mjs';
const heard = [], out = { rows: [], wrong: 0 }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const html = readFileSync(join(import.meta.dirname, 'target', 'page.html'), 'utf8');
  const server = createServer((q, r) => {
    if (q.url === '/log') { let t = ''; q.on('data', (c) => { t += c; }).on('end', () => { const e = JSON.parse(t); heard.push({ in: /\?B/.test(q.headers.referer) ? 'B' : 'A', got: e.got, detail: String(e.detail ?? '') }); r.end(); }); return; }
    r.setHeader('content-type', 'text/html'); r.end(html.replace('Ecu Page', `Ecu Between ${q.url.includes('B') ? 'B' : 'A'}`));
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const open = async (name, x) => {
    const child = spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', [`--user-data-dir=${join(folder, 'edge')}`, '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-background-mode', '--disable-features=msEdgeStartupBoost', `--window-position=${x},480`, '--window-size=520,460', `--app=http://127.0.0.1:${server.address().port}/?${name}`], { stdio: 'ignore' });
    if (name === 'A') ends.push(async () => { await new Promise((r) => spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }).on('exit', r)); server.close(); server.closeAllConnections(); });
    return until(async () => (await desk.ask('test.find', { title: `Ecu Between ${name}` }))[0], 25_000, 200);
  };
  const a = await open('A', 100); await sleep(1200); const b = await open('B', 160), cover = await target(desk, 'forms', 'Ecu Between', 200, 500); await sleep(1500);
  const window = (await agent.call('list_windows')).structuredContent.windows.find((w) => w.title === 'Ecu Between A').window;
  const ref = /\[(e\d+)\] textbox "Note"/.exec(text(await agent.call('read_window', { window })))?.[1];
  for (let n = 0; n < 5; n++) {
    await sleep(1800); await front.ask('front.show', { hwnd: cover.hwnd }); await sleep(900); heard.splice(0);
    const words = 'abcdefghij'.repeat(200), act = agent.call('press_key', { ref, text: words });
    await until(() => heard.some((e) => e.in === 'A' && e.got === 'text'), 6000, 5); await sleep(60 * n);
    // The left edge of their window shows beside the one in front
    const began = Date.now(), { rect } = await desk.ask('test.window', { hwnd: b.hwnd }); await clickAt(b, rect[0] + 22, rect[1] + 250); const clickedAfter = Date.now() - began, said = text(await act).replace(/\s+/g, ' '), took = Date.now() - began; await sleep(1500);
    const at = await desk.ask('test.window', { hwnd: b.hwnd }), holds = (await desk.ask('ui.read', { hwnd: a.hwnd })).nodes.find((node) => node.name === 'Note')?.value ?? '', inB = heard.filter((e) => e.in === 'B' && ['text', 'key'].includes(e.got)).length, lost = heard.filter((e) => e.in === 'B' && e.got === 'deactivated').length;
    const right = at.front && inB === 0 && lost <= 1 && (/^\S+ \S+ "[^"]*" Done/.test(said) ? holds === words : words.startsWith(holds)); if (!right) out.wrong++;
    out.rows.push({ n, right, clickedAfter, took, asAsked: holds === words, letters: `${holds.length} of ${words.length}`, inB, lost, front: at.front, said: said.replace(/(abcdefghij)+[a-j]*/g, '...').slice(0, 260) });
    await agent.call('fill', { window, fields: [{ ref, value: '' }] });
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
