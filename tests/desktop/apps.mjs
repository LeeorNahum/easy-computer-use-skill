// Real apps in windows of their own, for trying the tools by hand and in tests. Each is closed at the end.
import { spawn } from 'node:child_process';
import { ends, folder, sleep, until } from './desk.mjs';



/** A terminal window of its own */
export async function terminal(desk, title = 'Ecu Terminal') {
  spawn('wt.exe', ['-w', 'new', '--title', title, '--suppressApplicationTitle', 'cmd.exe', '/k', `cd /d ${folder}`], { stdio: 'ignore' });
  const win = await until(async () => (await desk.ask('test.find', { title })).find((w) => w.title?.includes(title)), 20_000, 400);
  if (!win) throw new Error('Terminal did not open a window');
  ends.push(async () => { await desk.request('test.close', { hwnd: win.hwnd }); await sleep(500); });
  return win;
}
