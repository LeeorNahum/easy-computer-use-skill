// An app can show a message at anything that is done to it, and then it waits for the answer. Whatever set it off comes back soon and names the
// message, and somebody else can answer it.
//   ECU_KINDS="classic forms wpf page"   with "only=press,leave_fill" for some acts, "minimized" to have the window minimized, "part=1/2"
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { built, done, ends, folder, helper, sleep, target, until } from './desk.mjs';

/** Longer than a call takes that a message holds up for a moment, and far less than the 20 s it has */
const SOON = 4000;
const env = testEnv({ ECU_TRACE: process.env.ECU_TRACE ?? '' }).env, agent = new Client(env), other = new Client(env), desk = helper(), front = helper('front');
after(async () => { agent.kill(); other.kill(); await done(); removeTestDirs(); });
await Promise.all([desk.ready, front.ready, agent.init(), other.init()]);
const asked = (process.env.ECU_KINDS || 'classic forms wpf page').split(' '), option = (name) => asked.find((word) => word.startsWith(`${name}=`))?.slice(name.length + 1), only = option('only')?.split(','), [nth, of] = (option('part') ?? '1/1').split('/').map(Number), minimized = asked.includes('minimized');
const file = join(folder, 'opened.txt'); writeFileSync(file, 'opened');
let count = 0;
async function open(kind) {
  const title = `Ecu Alerts ${++count}`, got = []; let child, send, close; const take = (line) => got.push(JSON.parse(line));
  if (kind === 'page') {
    const html = readFileSync(join(import.meta.dirname, 'target', 'alerts.html'), 'utf8').replace('TITLE', title), waiting = [], orders = [];
    const server = createServer((q, r) => {
      if (q.url === '/order') return orders.length ? r.end(orders.shift()) : waiting.push(r);
      if (q.url !== '/log') { r.setHeader('content-type', 'text/html'); return r.end(/^\/(\?|$)/.test(q.url) ? html : ''); }
      let body = ''; q.on('data', (c) => { body += c; }).on('end', () => { r.end(); take(body); });
    });
    await new Promise((r) => server.listen(0, '127.0.0.1', r));
    child = spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', [`--user-data-dir=${join(folder, `edge-alerts-${count}`)}`, '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-background-mode', '--disable-features=msEdgeStartupBoost', '--window-position=900,60', '--window-size=460,520', `--app=http://127.0.0.1:${server.address().port}/`], { stdio: 'ignore' });
    send = (order) => { const r = waiting.shift(); if (r) r.end(order); else orders.push(order); }; close = async () => { await new Promise((r) => spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }).on('exit', r)); server.close(); server.closeAllConnections(); };
  } else {
    child = spawn(built('Alerts'), [kind, title, '900', '60'], { stdio: ['pipe', 'pipe', 'inherit'] }); let rest = ''; child.stdout.setEncoding('utf8').on('data', (d) => { rest += d; const lines = rest.split('\n'); rest = lines.pop(); for (const line of lines) if (line.trim()) take(line); }); send = (order) => child.stdin.write(`${order}\n`); close = async () => { child.kill(); };
  }
  ends.push(close); const win = await until(async () => (await desk.ask('test.find', { title })).find((w) => kind === 'page' || w.pid === child.pid), 20_000, 100) ?? assert.fail(`${title} did not open`); await sleep(700);
  const window = (await agent.call('list_windows')).structuredContent.windows.find((w) => w.title.startsWith(title)).window, seen = (what) => got.some((m) => what in m);
  return { ...win, title, window, close, seen, arm: async (what) => { got.length = 0; send(`arm ${what}`); await until(() => seen('did'), 5000, 20) ?? assert.fail('the app took no order'); } };
}
/** The acts that leave a field come after the others, and choose something else, so that there is something to do */
let leaving = false, kindOf = '';
const click = (words) => (app) => ['click', { window: app.window, text: words }], fill = (words, value) => (app) => ['fill', { window: app.window, fields: [{ text: words, value }] }], ref = async (app, query) => /\[(e\d+)\]/.exec(text(await agent.call('find', { window: app.window, query })))?.[1] ?? assert.fail(`there is no ${query}`);
const acts = {
  press: [click('Press'), 'press'], tick: [(app) => (leaving ? click('Tick') : fill('Tick', true))(app), 'tick'], pick: [click('Second'), 'pick'], row: [async (app) => ['click', { ref: await ref(app, `option "Row ${leaving && kindOf !== 'page' ? 3 : 2}"`) }], 'row'], list: [async (app) => ['fill', { fields: [{ ref: await ref(app, 'combobox "Size"'), value: leaving ? 'Large' : 'Medium' }] }], 'list'],
  fill: [async (app) => ['fill', { fields: [{ ref: await ref(app, 'textbox "Name"'), value: leaving ? 'Ben' : 'Ann' }] }], 'fill'], key: [async (app) => ['press_key', { ref: await ref(app, 'textbox "Keys"'), key: 'Enter' }], 'key'],
  file: [async (app) => { await agent.call('click', { ref: await ref(app, 'button "Browse"') }); const box = await until(async () => (await agent.call('list_windows')).structuredContent.windows.find((w) => /^Ecu Alerts \d+ opens$|^Open$/.test(w.title)), 8000, 150); return ['file_dialog', { window: box?.window ?? app.window, paths: [file] }]; }, 'file'],
};
// The same acts, where leaving the field that had the keyboard shows the message
for (const name of ['press', 'tick', 'pick', 'row', 'list', 'fill', 'key']) acts[`leave_${name}`] = [acts[name][0], 'leave'];
acts.leave_text = [async (app) => ['press_key', { ref: await ref(app, 'textbox "Keys"'), text: 'abc' }], 'leave']; acts.leave_add = [async (app) => ['fill', { fields: [{ ref: await ref(app, 'textbox "Name"'), value: 'x', add: true }] }], 'leave'];
acts.leave_tab = [async (app) => ['press_key', { ref: await ref(app, 'textbox "Left"'), key: 'Tab' }], 'leave'];

for (const kind of asked.filter((word) => /^(classic|forms|wpf|page)$/.test(word))) test(`${kind}: a message that something shows holds up nobody`, async () => {
  const person = await target(desk, 'forms', `Ecu Alerts Person ${kind}`, 880, 40), wrong = []; let app = null;
  // Tab goes nowhere in a window whose app does nothing for it
  const names = Object.keys(acts).filter((name) => kind !== 'classic' || name !== 'leave_tab').filter((name) => !only || only.includes(name)).filter((_, n) => n % of === nth - 1);
  kindOf = kind;
  for (const name of names) {
    leaving = name.startsWith('leave');
    let told = '', took = -1, answer = '', later = -1; const [act, what] = acts[name];
    try {
      app ??= await open(kind);
      if (what === 'leave') { await agent.call('click', { ref: await ref(app, 'textbox "Left"') }); await sleep(150); }
      await front.ask('front.show', { hwnd: person.hwnd }); if (minimized) await agent.call('manage_window', { window: app.window, action: 'minimize' }); await sleep(200);
      const [tool, args] = await act(app); await app.arm(what); const from = Date.now(), first = agent.call(tool, args).then((r) => { took = Date.now() - from; told = text(r).replace(/\s+/g, ' '); });
      if (!await until(() => app.seen('asks'), 5000, 20)) {
        // Some acts need no focus, and then no field is left
        await first; if (what === 'leave' && took <= SOON && /Done/.test(told)) { console.log(`| ${kind} | ${name} | leaves no field | ${took} ms |`); continue; }
        wrong.push(`${name}: the app showed no message`); console.log(`| ${kind} | ${name} | NO MESSAGE | ${took} ms | ${told.slice(0, 160)} |`); await app.close(); app = null; continue; }
      await Promise.race([first, sleep(SOON)]); await sleep(150);
      const box = (await other.call('list_windows')).structuredContent.windows.find((w) => w.title === `${app.title} says`), at = Date.now(), r = await other.call('click', { window: box?.window ?? app.window, text: 'OK' }); later = Date.now() - at; answer = text(r).replace(/\s+/g, ' '); await until(() => app.seen('answered'), 1500, 30);
      const free = app.seen('answered'), named = /says|Is this right/.test(told), right = took >= 0 && took <= SOON && named && free && later <= SOON; await first;
      console.log(`| ${kind} | ${name} | ${right ? 'right' : 'WRONG'} | ${took} ms${named ? '' : ', not named'} | OK by another: ${later} ms${free ? '' : ', NOT ANSWERED'} | ${told.slice(0, right ? 110 : 200)} |${right ? '' : `| ${answer.slice(0, 160)} |`}`);
      if (!right) { wrong.push(`${name}: ${took} ms, ${named ? '' : 'not '}named, OK ${later} ms, ${free ? '' : 'not '}answered`); await app.close(); app = null; }
    } catch (error) { wrong.push(`${name}: ${error.message}`); console.log(`| ${kind} | ${name} | NOT PLAYED | ${error.message.slice(0, 160)} |`); await app?.close(); app = null; }
  }
  await app?.close(); assert.deepEqual(wrong, []);
});
