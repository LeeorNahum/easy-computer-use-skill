// A text of two lines in every shell and terminal window: a line break runs the line, and every letter arrives, also those that repeat and
// those typed while the shell is still busy with the line before. ECU_KINDS picks some of them.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, ends, folder, helper, sleep, until } from './desk.mjs';

const client = new Client(testEnv().env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);

const git = 'C:/Program Files/Git', words = `Ab @{x}[y] é ß éé 哈哈 ll >> aabb 1100 LLlL --== ${'lloo'.repeat(90)}`;
const terminal = (title, ...shell) => spawn('wt.exe', ['-w', 'new', '--title', title, '--suppressApplicationTitle', '-d', folder, ...shell], { stdio: 'ignore' });
// Node starts a console program without a window of its own
const console_ = (line) => spawn('powershell.exe', ['-NoProfile', '-Command', `Start-Process conhost.exe -ArgumentList '${line.replaceAll("'", "''")}'`], { stdio: 'ignore', cwd: folder, windowsHide: true });
const power = (file, word) => `${word === 'one' ? 'Start-Sleep -Milliseconds 900; ' : ''}Set-Content -Encoding utf8 -Path ${file}-${word}.txt -Value "${words} ${word}"`, plain = (file, word) => `echo ${word}ll> ${file}-${word}.txt`;
const shells = {
  'terminal-powershell': [(t) => terminal(t, 'powershell.exe', '-NoLogo', '-NoProfile'), power],
  'terminal-cmd': [(t) => terminal(t, 'cmd.exe'), plain],
  'terminal-bash': [(t) => terminal(t, `${git}/bin/bash.exe`, '--norc', '-i'), plain],
  'console-powershell': [(t) => console_(`powershell.exe -NoLogo -NoProfile -NoExit -Command "$host.UI.RawUI.WindowTitle='${t}'"`), power],
  'console-cmd': [(t) => console_(`cmd.exe /k title ${t}`), plain],
  mintty: [(t) => spawn(`${git}/usr/bin/mintty.exe`, ['-t', t, '-e', '/usr/bin/bash', '--norc', '-i'], { stdio: 'ignore', cwd: folder }), plain],
};
for (const name of (process.env.ECU_KINDS ?? Object.keys(shells).join(' ')).split(' ')) test(`${name}: two lines run one after the other`, { skip: /bash|mintty/.test(name) && !existsSync(git) }, async (t) => {
  const [open, line] = shells[name], title = `Ecu ${name}`, file = (word) => join(folder, `${name}-${word}.txt`);
  open(title);
  const win = await until(async () => (await desk.ask('test.find', { title: '' })).find((w) => w.title.includes(title)), 20_000, 300);
  assert.ok(win, 'the window opened');
  ends.push(async () => { await desk.request('test.close', { hwnd: win.hwnd }); await sleep(500); });
  await sleep(2500);
  const window = (await client.call('list_windows')).structuredContent.windows.find((w) => w.title.includes(title)).window;
  const said = text(await client.call('press_key', { window, text: `${line(name, 'one')}\n${line(name, 'two')}\n` }));
  t.diagnostic(said.replaceAll('\n', ' | ').slice(0, 400));
  assert.ok(await until(() => existsSync(file('two')) && readFileSync(file('two')).length > 3, 8000), 'both lines ran');
  await sleep(200);
  for (const word of ['one', 'two']) assert.equal(readFileSync(file(word), 'utf8').replace('\ufeff', '').trim(), line === power ? `${words} ${word}` : `${word}ll`);
});
