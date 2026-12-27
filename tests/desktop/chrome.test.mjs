// A covered window of Chrome's own, which is never put out of sight: each action several times without `real`, and what a read says.
// Beside it stands a window like those Easy Browser Use holds, fully transparent, which has to stay as it is.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, ends, helper, page, sleep, target, until, watcher } from './desk.mjs';

const { env } = testEnv(), client = new Client(env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);
const TIMES = 5;
const shell = (script) => execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8', windowsHide: true }).trim();
const USER32 = 'Add-Type -Name U -Namespace E -MemberDefinition \'[DllImport("user32.dll")] public static extern int SetWindowLongW(IntPtr h, int i, int v); [DllImport("user32.dll")] public static extern int GetWindowLongW(IntPtr h, int i); [DllImport("user32.dll")] public static extern bool SetLayeredWindowAttributes(IntPtr h, uint c, byte a, uint f);\';';

// The page of a covered window runs slowly, so what reached it can show up seconds later
//   ECU_KINDS="ui keys wheel"
for (const [what, real] of [['a press, a tick and a row', false], ['a filled field, text and a key', 'keys'], ['the wheel', 'wheel']].filter(([, real]) => (process.env.ECU_KINDS || 'ui keys wheel').split(' ').includes(real || 'ui'))) test(`chrome: ${what} in a covered window, without being asked twice`, { timeout: 110_000 }, async t => {
  const held = await page(desk, { title: `Ecu Held ${real}`, chrome: true, at: [700, 420] });
  shell(`${USER32} $h=[IntPtr]${held.hwnd}; [void][E.U]::SetWindowLongW($h, -20, [E.U]::GetWindowLongW($h, -20) -bor 0x80020); [void][E.U]::SetLayeredWindowAttributes($h, 0, 0, 2)`);
  const look = async () => { const { alpha, rect, minimized, enabled, look } = await desk.ask('test.window', { hwnd: held.hwnd }); return JSON.stringify({ alpha, rect, minimized, enabled, look }); };
  const before = await look();

  const w = await page(desk, { title: `Ecu Chrome ${real}`, chrome: true });
  assert.ok(await until(() => w.got().some(e => e.got === 'started'), 15_000));
  const cover = await target(desk, 'forms', `Ecu Cover ${real}`, 150, 100);
  await desk.ask('test.place', { hwnd: cover.hwnd, rect: [150, 100, 700, 600] });
  // In front like any other window. One that always stays on top would cover Chrome in front too, and its page would never be drawn.
  const lay = async () => {
    const over = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === `Ecu Cover ${real}`).window;
    await client.call('manage_window', { window: over, action: 'front' });
    assert.ok((await desk.ask('test.window', { hwnd: cover.hwnd })).front, 'the cover is in front');
  };
  await lay();
  await sleep(1500);
  const watch = watcher(`chrome-${real}`);
  await watch.ready();
  w.heard(); held.heard();
  const listed = (await client.call('list_windows')).structuredContent.windows;
  assert.ok(!listed.some(x => x.title.startsWith('Ecu Held')), 'a held window is in no list');
  const window = listed.find(x => x.title.startsWith(`Ecu Chrome ${real}`)).window;
  const call = async (name, args, wanted) => {
    const began = performance.now(), result = await client.call(name, args), took = Math.round(performance.now() - began);
    const heard = [], hear = () => { heard.push(...w.heard().filter(e => !/^(visible|activated|deactivated)/.test(e))); return !wanted || heard.some(wanted); };
    await sleep(300);
    await until(hear, 4000, 200);
    t.diagnostic(`${name} ${JSON.stringify(args)} ${took} ms: ${text(result).replaceAll('\n', ' | ').slice(0, 260)} >> ${heard.join(' | ')}`);
    return { text: text(result), error: result.isError === true, heard };
  };
  const read = await call('read_window', { window });
  t.diagnostic(`read while covered: ${read.text.includes('button "Save"') ? 'the page is there' : 'the page is missing'}, ${/Call manage_window with action front/.test(read.text) ? 'and it says so' : 'without a word about it'}`);
  assert.ok(read.text.includes('button "Save"') || /Call manage_window with action front/.test(read.text));
  if (!read.text.includes('button "Save"')) {
    await call('manage_window', { window, action: 'front' });
    await sleep(500);
    assert.ok((await call('read_window', { window })).text.includes('button "Save"'));
    await lay();
    await sleep(800);
  }
  const arrived = { ui: { press: 0, tick: 0, row: 0 }, keys: { fill: 0, type: 0, key: 0 }, wheel: { scroll: 0 } }[real || 'ui'];
  const count = async (what, name, args, wanted) => { if ((await call(name, { window, ...args }, wanted)).heard.filter(wanted).length === 1) arrived[what]++; };
  for (let n = 1; n <= TIMES; n++) {
    if (real === 'keys') {
      await count('fill', 'fill', { fields: [{ text: 'Note', value: `Words ${n}` }] }, e => e === `text Words ${n}`);
      await count('type', 'press_key', { text: '!' }, e => e === `text Words ${n}!`);
      await count('key', 'press_key', { key: 'F8' }, e => e === 'key F8');
    } else if (real) {
      if ((await call('scroll', { window, direction: n % 2 ? 'down' : 'up' }, e => e.startsWith('scroll'))).heard.some(e => e.startsWith('scroll'))) arrived.scroll++;
    } else {
      await count('press', 'click', { text: 'Save' }, e => e.startsWith('click Save'));
      await count('tick', 'fill', { fields: [{ text: 'Bold', value: n % 2 === 1 }] }, e => e === `check ${n % 2 === 1}`);
      await count('row', 'click', { text: `Row ${n}` }, e => e === `select Row ${n}`);
    }
  }
  t.diagnostic(`ms in front: ${[...readFileSync(join(env.ECU_STATE_DIR, 'server.log'), 'utf8').matchAll(/(\d+) ms in front/g)].map(m => m[1]).join(' ')}`);
  t.diagnostic(`arrived out of ${TIMES}: ${JSON.stringify(arrived)}`);

  // While Easy Browser Use has the shared lock, nothing here takes the front
  if (real === 'keys') {
    const holder = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', "$m=New-Object Threading.Mutex($false,'Local\\easy-browser-use-helper-desktop'); [void]$m.WaitOne(); 'held'; Start-Sleep 4; $m.ReleaseMutex()"], { stdio: ['ignore', 'pipe', 'ignore'], windowsHide: true });
    ends.push(() => holder.kill());
    await new Promise(r => holder.stdout.once('data', r));
    const began = performance.now();
    const late = await call('press_key', { window, key: 'F8' }, e => e === 'key F8');
    t.diagnostic(`with the shared lock held for 4 s, the key took ${Math.round(performance.now() - began)} ms`);
    assert.ok(performance.now() - began > 2500 && (late.error || late.heard.includes('key F8')), 'it waited for the lock');
  }

  const seen = await watch.stop();
  t.diagnostic(`front: ${JSON.stringify(seen.filter(l => l.kind === 'front').map(l => l.who))}, ${JSON.stringify(seen.at(-1))}`);
  assert.equal(await look(), before, 'the held window is as it was');
  assert.deepEqual(held.heard().filter(e => !e.startsWith('visible')), [], 'and nothing reached it');
  for (const [what, times] of Object.entries(arrived)) assert.equal(times, TIMES, what);
});
