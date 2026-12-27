// Windows puts a button of its phone link into the dialog, "Upload from mobile". Nothing here goes near it.
// The Open dialog of a page is answered while the pointer rests on one of its buttons and the button's tip shows. The tip is no message.
import { spawnSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, ends, folder, helper, page, pointAt, sleep, target, until } from './desk.mjs';
const out = { rows: [], wrong: 0 }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
// The windows that belong to the dialog, by class
const owned = (hwnd) => spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `Add-Type 'using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;public static class O{delegate bool P(IntPtr h,IntPtr l);[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);[DllImport("user32.dll")]static extern IntPtr GetWindow(IntPtr h,uint c);[DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);[DllImport("user32.dll")]public static extern bool IsWindowEnabled(IntPtr h);[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);public static string All(IntPtr d){var o=new List<string>();EnumWindows((h,l)=>{if(IsWindowVisible(h)&&GetWindow(h,4)==d){var s=new StringBuilder(99);GetClassNameW(h,s,99);o.Add(s.ToString());}return true;},IntPtr.Zero);return string.Join(",",o)+" | dialog enabled "+IsWindowEnabled(d);}}'; [O]::All([IntPtr]${hwnd})`], { encoding: 'utf8', windowsHide: true }).stdout.trim();
try {
  const p = await page(desk, { title: 'Ecu Dialog', at: [760, 420], size: [520, 500], query: '&file=1' });
  await until(() => p.got().some((e) => e.got === 'started'), 12_000); await sleep(800);
  const list = async () => (await agent.call('list_windows')).structuredContent.windows, window = (await list()).find((w) => w.title === 'Ecu Dialog').window, file = join(folder, 'attach me.txt'); writeFileSync(file, 'x');
  for (let n = 0; n < 3; n++) {
    const attach = /\[(e\d+)\] button "Attach/.exec(text(await agent.call('find', { window, query: 'Attach' })))?.[1]; await agent.call('click', { ref: attach });
    const dialog = await until(async () => (await list()).find((w) => w.title === 'Open' && w.over === window), 6000, 150), own = (await desk.ask('test.find', { title: 'Open' })).find((w) => w.class === '#32770');
    await sleep(2200); await front.ask('front.show', { hwnd: own.hwnd }); await sleep(900); // the click is over, so nobody gives the front back any more
    const button = (await desk.ask('ui.read', { hwnd: own.hwnd })).nodes.find((node) => node.kind === 'button' && /^(Refresh|Back |Forward |Up to |Change your view|Get help)/i.test(node.name) && !/mobile|phone/i.test(node.name) && node.box); if (!button) throw new Error('no plain button of the dialog was found');
    const now = await desk.ask('test.window', { hwnd: own.hwnd }); (out.dialogs ??= []).push({ rect: now.rect, front: now.front, box: button?.box, name: button?.name?.slice(0, 20), above: await Promise.all(now.above.map(async (hwnd) => { const w = await desk.ask('test.window', { hwnd }); return `${w.class.split('.')[0]} ${w.rect}`; })) });
    await pointAt(own, (button.box[0] + button.box[2]) >> 1, (button.box[1] + button.box[3]) >> 1); await sleep(1100);
    const has = owned(own.hwnd), from = p.got().length, answered = text(await agent.call('file_dialog', { window: dialog.window, paths: [file] })).replace(/\s+/g, ' ').replaceAll(folder, '...').slice(0, 400);
    const right = !!await until(() => p.got().slice(from).some((e) => e.got === 'file' && e.detail === 'attach me.txt'), 3000); if (!right) out.wrong++;
    out.rows.push({ right, on: button.name.slice(0, 20), has, answered });
    if (!right) await agent.call('file_dialog', { window: dialog.window, cancel: true });
    await sleep(500);
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
