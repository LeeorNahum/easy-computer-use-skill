// What the desktop tests share: a helper spoken to directly, test windows that log what truly reached them, and a watcher
// that records the front window, the pointer, injected input and new windows. Everything started here ends with done().
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { goOn, program, removeTestDirs, testEnv } from '../program/fakes.mjs';

const here = dirname(fileURLToPath(import.meta.url));
export { sleep };
const root = process.env.ECU_TEST_ROOT ?? tmpdir();
mkdirSync(root, { recursive: true });
export const folder = mkdtempSync(join(root, 'ecu-desk-'));
export const ends = [];

/** Builds one of the C# programs beside this file with the compiler every Windows has */
export function built(name) {
  const source = join(here, 'target', `${name}.cs`), exe = join(root, `${name}.exe`);
  if (!existsSync(exe) || statSync(exe).mtimeMs < statSync(source).mtimeMs) {
    const net = 'C:/Windows/Microsoft.NET/Framework64/v4.0.30319';
    const wpf = ['PresentationFramework', 'PresentationCore', 'WindowsBase', 'System.Xaml', 'UIAutomationTypes', 'UIAutomationProvider'].map((n) => `/r:${n}.dll`);
    execFileSync(`${net}/csc.exe`, ['/nologo', '/target:winexe', `/out:${exe}`, `/lib:${net},${net}/WPF`, '/r:System.Windows.Forms.dll', '/r:System.Drawing.dll', ...wpf, source], { windowsHide: true });
  }
  return exe;
}
export const lines = (file) => existsSync(file) ? readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)) : [];
export async function until(look, ms = 8000, every = 60) {
  for (const end = Date.now() + ms; ;) {
    const found = await look();
    if (found || Date.now() > end) return found;
    await sleep(every);
  }
}

/** A helper process of the program under test. kind is what it is for: front, or app */
export function helper(kind = 'app 0', env = testEnv().env) {
  const child = spawn(program, ['helper', '--for', kind], { env, stdio: ['pipe', 'pipe', 'inherit'] });
  const waiting = new Map(); let next = 1, buffer = '', ready;
  const h = { child, env, ready: new Promise((r) => { ready = r; }), gone: new Promise((r) => child.on('exit', r)) };
  child.stdout.setEncoding('utf8').on('data', (chunk) => {
    buffer += chunk;
    for (let nl; (nl = buffer.indexOf('\n')) >= 0; buffer = buffer.slice(nl + 1)) {
      const m = JSON.parse(buffer.slice(0, nl));
      if (m.type === 'ready') ready();
      if (m.type === 'retiring') h.retired = true;
      if (m.type === 'event') waiting.get(m.id)?.event?.(m);
      if (m.type === 'response') waiting.get(m.id)?.done(m);
    }
  });
  h.request = (op, params = {}, event) => {
    const id = `h${next++}`, began = performance.now();
    child.stdin.write(`${JSON.stringify({ type: 'request', id, op, params: { timeoutMs: 15000, ...params } })}\n`);
    return new Promise((r) => waiting.set(id, { event, done: (m) => r({ ...m, took: Math.round(performance.now() - began) }) }));
  };
  /** The result, or a thrown error that names what the helper said */
  h.ask = async (op, params) => { goOn(); const r = await h.request(op, params); if (!r.ok) throw new Error(`${op}: ${JSON.stringify(r.error)}`); return r.result; };
  ends.push(() => child.stdin.end());
  return h;
}

/** What reached a window since the last time it was asked, each as one text */
// What a page tells comes in requests of their own, which can overtake each other, so it is put in the order in which the page sent it
const heard = (all) => { let from = 0; return () => { const every = all(), fresh = every.slice(from).sort((a, b) => (a.at ?? 0) - (b.at ?? 0)); from = every.length; return fresh.map((e) => `${e.got} ${e.detail}`.trim()); }; };

/** Closes the tabs of a test's own files in a Notepad window, since Notepad keeps every tab for the next time. Another tab stays. */
export async function closeTabs(agent, window, names) {
  const read = async () => (await agent.call('read_window', { window })).content.map((c) => c.text ?? '').join('\n');
  for (let i = 0; i < 12; i++) {
    if (!(await agent.call('list_windows')).structuredContent.windows.some((w) => w.window === window)) return true;
    const tabs = [...(await read()).matchAll(/\[(e\d+)\] tab "([^"]*)"(?: \(([^)]*)\))?/g)].map((m) => ({ ref: m[1], name: m[2].replace(/\. (Unm|M)odified\.?$/, ''), now: /selected/.test(m[3] ?? '') }));
    const own = tabs.find((t) => names.includes(t.name) && t.now) ?? tabs.find((t) => names.includes(t.name)); if (!own) return true;
    if (!own.now) { await agent.call('click', { ref: own.ref }); await sleep(400); continue; }
    await agent.call('press_key', { window, key: 'Control+W', real: true }); await sleep(700);
    const no = /\[(e\d+)\] button "Don.t save"/.exec(await read())?.[1]; if (no) { await agent.call('click', { ref: no }); await sleep(700); }
  }
  return false;
}

/** The size File Explorer opens every folder with, one for each kind of display. It keeps that of the window closed last, also a tiny one. */
const PLACE = "$k='HKCU:\\Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\Shell\\Bags\\AllFolders\\Shell'";
export const explorerPlace = () => execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `${PLACE}; $i=Get-Item $k; ($i.GetValueNames() | Where-Object { $_ -like 'WinPos*' } | ForEach-Object { "$_=$($i.GetValue($_))" }) -join ';'`], { encoding: 'utf8', windowsHide: true }).trim();
export const putExplorerPlace = (kept) => execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `${PLACE}; foreach ($one in '${kept}'.Split(';')) { $n,$v=$one.Split('='); if ($n) { Set-ItemProperty $k -Name $n -Value ([int]$v) -Type DWord } }`], { windowsHide: true });

/** A File Explorer window of its own, minimized */
export async function explorer(desk, path) {
  const shell = (script) => execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8', windowsHide: true });
  const open = () => shell('(New-Object -ComObject Shell.Application).Windows() | ForEach-Object { $_.HWND }').split(/\s+/).filter(Boolean);
  const before = open(), kept = explorerPlace();
  shell(`Start-Process explorer.exe -ArgumentList '${path}' -WindowStyle Minimized`);
  const hwnd = await until(() => open().find((h) => !before.includes(h)), 10_000, 400);
  if (!hwnd) throw new Error('File Explorer did not open');
  ends.push(() => {
    shell(`(New-Object -ComObject Shell.Application).Windows() | Where-Object { $_.HWND -eq ${hwnd} } | ForEach-Object { $_.Quit() }; Start-Sleep -Milliseconds 1200`);
    putExplorerPlace(kept);
  });
  // Opened minimized, it would come back tiny and off the screen. 4 shows it without the front, and 7 minimizes it again.
  await desk.ask('test.show', { hwnd: Number(hwnd), how: 4 }); await sleep(400);
  await desk.ask('test.place', { hwnd: Number(hwnd), rect: [260, 110, 1000, 700] }); await sleep(200);
  await desk.ask('test.show', { hwnd: Number(hwnd), how: 7 });
  return Number(hwnd);
}

/** A classic or WPF test window, which opens without taking the front */
export async function target(desk, kind, title, x, y, program = 'Target', more = []) {
  const log = join(folder, `${title.replace(/\W/g, '')}.jsonl`);
  const child = spawn(built(program), [kind, log, title, String(x), String(y), ...more], { stdio: 'ignore' });
  ends.push(() => child.kill());
  const win = await until(async () => (await desk.ask('test.find', { title })).find((w) => !w.pid || w.pid === child.pid), 20_000, 200);
  if (!win) throw new Error(`${title} did not open`);
  // hang() has it stop answering for twelve seconds
  return { ...win, child, got: () => lines(log), heard: heard(() => lines(log)), hang: () => writeFileSync(`${log}.hang`, '') };
}

/** A page in a Chromium window without a tab bar, in a throwaway profile of Edge */
export async function page(desk, { title = 'Ecu Page', at = [200, 150], size = [540, 460], args = [], rows = 200, query = '', file = 'page.html', chrome = false } = {}) {
  const got = [];
  const html = readFileSync(join(here, 'target', file), 'utf8').replace(/Ecu Page|TITLE/, title);
  const server = createServer((q, r) => {
    if (q.url !== '/log') { r.setHeader('content-type', 'text/html'); return r.end(/^\/(\?|$)/.test(q.url) ? html : ''); }
    let body = ''; q.on('data', (c) => { body += c; }).on('end', () => { got.push(JSON.parse(body)); r.end(); });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const child = spawn(chrome ? 'C:/Program Files/Google/Chrome/Application/chrome.exe' : 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', [`--user-data-dir=${join(folder, `${chrome ? 'chrome' : 'edge'}-${title.replace(/\W/g, '')}`)}`, '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-background-mode', '--disable-features=msEdgeStartupBoost', `--window-position=${at}`, `--window-size=${size}`, ...args, `--app=http://127.0.0.1:${server.address().port}/?rows=${rows}${query}`], { stdio: 'ignore' });
  ends.push(async () => { await new Promise((r) => spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }).on('exit', r)); server.close(); server.closeAllConnections(); });
  const win = await until(async () => (await desk.ask('test.find', { title })).find((w) => w.pid === child.pid && w.class.startsWith('Chrome_WidgetWin')), 25_000, 200);
  if (!win) throw new Error('the page did not open');
  return { ...win, child, got: () => got, heard: heard(() => got), seen: () => got.filter((e) => e.got === 'visible').map((e) => e.detail) };
}

/** Records what happens on the desktop until stop() */
export function watcher(name) {
  const out = join(folder, `watch-${name}.jsonl`), stop = join(folder, `watch-${name}.stop`);
  const child = spawn(built('Watch'), ['watch', out, stop, '110'], { stdio: 'ignore', windowsHide: true });
  const gone = new Promise((r) => child.on('exit', r));
  ends.push(() => child.kill());
  return { now: () => lines(out), ready: () => until(() => lines(out).some((l) => l.kind === 'listening'), 10_000), stop: async () => { writeFileSync(stop, ''); await gone; return lines(out); } };
}

// What a person does is played only from here. Each click and key looks first whose window it would reach, and goes out only to one the test
// names. A test names windows it opened.
const play = (what, ...args) => new Promise((resolve, no) => spawn(built('Watch'), [what, ...args.map(String)], { stdio: 'ignore', windowsHide: true }).on('exit', (code) => (code ? no(new Error(`the played ${what} did not go out, since another window was there`)) : resolve())));
/** One click on a point of a window */
export const clickAt = (window, x, y) => play('click', x, y, window.hwnd);
/** The pointer comes to rest on a point of a window */
export const pointAt = (window, x, y) => play('point', x, y, window.hwnd);
/** Small letters and digits, while a window has the front */
export const typeIn = (window, letters) => play('type', window.hwnd, letters);
/** Has keys come in all the while, as when somebody types, whenever one of these windows has the front */
export function typing(seconds, windows) {
  const child = spawn(built('Watch'), ['keys', String(seconds), windows.map((w) => w.hwnd).join(',')], { stdio: 'ignore', windowsHide: true });
  ends.push(() => child.kill());
}

export async function done() {
  for (const end of ends.splice(0).reverse()) { try { await end(); } catch {} }
  await until(() => { try { rmSync(folder, { recursive: true, force: true }); return true; } catch { return false; } }, 10_000, 500) || console.log(`left behind: ${folder}`);
  removeTestDirs();
}

/** T3 Code puts its command into the user's real PATH, whatever folders it is given. This takes out what copies in these test folders put there. */
function cleanPath() {
  const own = join(folder, '..', 'ecu-desk-').replaceAll("'", "''");
  execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `$k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment',$true); $was=[string]$k.GetValue('Path','','DoNotExpandEnvironmentNames'); $now=@($was.Split(';') | Where-Object { -not $_.StartsWith('${own}') }) -join ';'; if ($now -cne $was) { $k.SetValue('Path',$now,$k.GetValueKind('Path')) }`], { stdio: 'ignore', windowsHide: true });
}

/** A second copy of T3 Code with a home, data folder and user folder of its own, and none of the agents' programs on its path */
export async function t3code(desk) {
  const home = join(folder, 't3'), data = join(home, 'Roaming');
  mkdirSync(data, { recursive: true });
  const { SystemRoot, SystemDrive, TEMP, TMP, LOCALAPPDATA } = process.env;
  const env = { SystemRoot, SystemDrive, TEMP, TMP, LOCALAPPDATA: join(home, 'Local'), PATH: `${process.env.ECU_T3_PATH ? `${process.env.ECU_T3_PATH};` : ""}${SystemRoot}\\System32;${SystemRoot}`, APPDATA: data, USERPROFILE: home, T3CODE_HOME: join(home, '.t3'), T3CODE_DISABLE_AUTO_UPDATE: '1', T3CODE_TELEMETRY_ENABLED: 'false', T3CODE_OTEL_SDK_DISABLED: 'true', T3CODE_DESKTOP_APP_USER_MODEL_ID: 'ecu.test.t3code' };
  mkdirSync(env.LOCALAPPDATA, { recursive: true });
  ends.push(cleanPath);
  const child = spawn(join(LOCALAPPDATA, 'Programs', 't3code', 'T3 Code (Beta).exe'), [], { env, stdio: 'ignore' });
  ends.push(() => new Promise((r) => spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }).on('exit', r)));
  const win = await until(async () => (await desk.ask('test.find', { title: 'T3 Code' })).find((w) => w.pid === child.pid), 40_000, 300);
  if (!win) throw new Error('T3 Code did not open');
  return { ...win, child };
}
/** Goes past T3 Code's first pages without signing in. It draws them anew while it starts, so they are read again for each press. */
export async function pastFirstPage(desk, hwnd) {
  let buttons = [];
  const through = await until(async () => {
    const all = (await desk.ask('ui.read', { hwnd }).catch(() => ({ nodes: [] }))).nodes, next = ['Skip for now', 'Start without an agent'].map((name) => all.find((n) => n.name === name)).find(Boolean); buttons = all.filter((n) => n.kind === 'button').map((n) => n.name);
    if (next) { await desk.ask('ui.act', { hwnd, target: next, do: 'press' }).catch(() => {}); await sleep(1200); }
    return !next && buttons.includes('New thread');
  }, 45_000, 400);
  if (!through) throw new Error(`T3 Code did not get past its first pages. It has: ${buttons.join(', ')}`);
  await sleep(1000);
}
