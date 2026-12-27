// Small things around real input and administrator windows: a click whose place is covered is no "unsure", the pointer stays where it
// is once somebody has touched the mouse or the keyboard, and a picture of an administrator window belongs to the user.
import { execFileSync } from 'node:child_process';
import { existsSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { built, done, folder, helper, sleep, target, until, watcher } from './desk.mjs';
const out = {}, agent = new Client(testEnv().env), desk = helper(), front = helper('front');
await Promise.all([agent.init(), desk.ready, front.ready]);
const shell = (script) => execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8', windowsHide: true, timeout: 20_000 }).trim();
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160), w = await target(desk, 'forms', 'Ecu Small', 700, 200);
  const rect = async (win) => (await desk.ask('test.window', { hwnd: win.hwnd })).rect, [x, y] = await rect(w), [cx, cy] = await rect(cover);
  // A place in another window, where this one does not reach
  const covered = await front.request('front.input', { hwnd: w.hwnd, steps: [{ click: 'left', at: [cx + 60, cy + 12] }] });
  out.covered = { code: covered.error?.code, unsure: !!covered.error?.data?.outcomeUnknown, message: covered.error?.message };
  const watch = watcher('small'); await watch.ready();
  const pointer = () => { const at = watch.now().filter((l) => l.kind === 'pointer').at(-1); return at && [at.x, at.y]; };
  const step = (touch) => { const answer = front.request('front.input', { hwnd: w.hwnd, steps: [{ move: [x + 80, y + 12] }, { wait: 900 }, { move: [x + 90, y + 12] }] }); if (touch) setTimeout(() => front.request('front.touch'), 0); return answer; };
  const alone = await step(false); await sleep(400);
  out.alone = { ok: alone.ok, pointer: pointer(), backAway: String(pointer()) !== String([x + 90, y + 12]) };
  // Somebody touches the mouse once the step has moved the pointer
  await sleep(900);
  const before = watch.now().filter((l) => l.kind === 'pointer').length, busy = step(false);
  await until(() => watch.now().filter((l) => l.kind === 'pointer').length > before, 6000, 20); await front.request('front.touch');
  const stopped = await busy; await sleep(400);
  out.touched = { code: stopped.error?.code, pointer: pointer(), stays: String(pointer()) === String([x + 80, y + 12]) };
  // Administrator
  const title = 'Ecu Admin small', file = join(folder, 'admin.png');
  shell(`Start-Process -FilePath '${built('Target')}' -Verb RunAs -ArgumentList 'forms','"${join(folder, 'admin.jsonl')}"','"${title}"','300','420'`);
  if (!await until(async () => (await desk.ask('test.find', { title }))[0], 20_000, 200)) throw new Error('the administrator window did not open');
  const { window } = (await agent.call('list_windows')).structuredContent.windows.find((one) => one.title === title);
  const said = text(await agent.call('screenshot', { window, path: file })).replace(/\s+/g, ' ').slice(0, 160);
  out.picture = { said, bytes: existsSync(file) && statSync(file).size, owner: existsSync(file) && shell(`(Get-Acl '${file}').Owner -eq [Security.Principal.WindowsIdentity]::GetCurrent().Name`) };
  out.closed = text(await agent.call('manage_window', { window, action: 'close' })).replace(/\s+/g, ' ').slice(0, 80);
} catch (error) { out.error = error.stack; }
agent.kill();
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
