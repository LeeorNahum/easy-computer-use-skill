// Fronts that must not come back: a window that hides itself when it loses the front, as a flyout does, and one that an old record names.
import { spawn } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, program, testEnv } from '../program/fakes.mjs';
import { done, folder, helper, sleep, target, until, watcher } from './desk.mjs';
const rounds = Number(process.argv[2] ?? 4), out = { flyouts: [] }, front = helper('front'); await front.ready;
try {
  const w = await target(front, 'forms', 'Ecu Typed', 230, 150), next = await target(front, 'forms', 'Ecu Next', 700, 150);
  const script = join(folder, 'flyout.ps1');
  writeFileSync(script, `Add-Type -AssemblyName System.Windows.Forms
$first = New-Object Windows.Forms.Form; $first.Show(); $first.Close()
$f = New-Object Windows.Forms.Form; $f.Text = 'Ecu Flyout'; $f.Add_Deactivate({ $f.Hide() }); $f.Show(); [Windows.Forms.Application]::Run()`);
  const state = async (x) => { const s = await front.ask('test.window', { hwnd: x.hwnd }); return { front: s.front, place: s.place }; };
  const watch = watcher('odd'); await watch.ready();
  for (let round = 0; round < rounds; round++) {
    const child = spawn('powershell.exe', ['-NoProfile', '-STA', '-ExecutionPolicy', 'Bypass', '-File', script], { stdio: 'ignore', windowsHide: true });
    const fly = await until(async () => (await front.ask('test.find', { title: 'Ecu Flyout' }))[0], 20_000, 200);
    await sleep(900); await front.ask('front.show', { hwnd: next.hwnd }); await sleep(800); await front.ask('front.show', { hwnd: fly.hwnd });
    const inFront = (await state(fly)).front;
    await sleep(900);
    const before = { next: (await state(next)).place, typed: (await state(w)).place };
    const from = Date.now(), r = await front.request('front.input', { hwnd: w.hwnd, steps: [{ click: 'left', at: [w.rect[0] + 60, w.rect[1] + 80] }, { text: 'one' }] });
    const states = async () => ({ flyout: await state(fly), next: await state(next), typed: await state(w) });
    const atOnce = await states(); await sleep(300); const later = await states(); await sleep(700);
    out.flyouts.push({ inFront, before, typed: [r.ok, w.got().filter((e) => e.got === 'text').at(-1)?.detail], home: r.result?.input?.home, right: later.next.front, atOnce, later, fronts: watch.now().filter((l) => l.kind !== 'input' && l.t >= from - 1800).map((l) => `${l.t - from} ${l.kind} ${(l.who ?? '').replace(/\[.*/, '')}`) });
    child.kill();
  }
  await watch.stop();

  // A record from long ago names a window that is there and is not in front
  await sleep(900); await front.ask('front.show', { hwnd: next.hwnd });
  const { env } = testEnv(); mkdirSync(env.ECU_STATE_DIR, { recursive: true });
  const began = await front.ask('test.began', { pid: w.pid });
  writeFileSync(join(env.ECU_STATE_DIR, 'front.json'), JSON.stringify({ window: w.hwnd, pid: w.pid, began, pointer: [5, 5], at: Date.now() - 3_600_000, worked: 0, helper: 4 }));
  const agent = new Client(env, program); await agent.init(); await agent.call('list_windows'); await sleep(2500);
  out.oldRecord = { nextStillInFront: (await state(next)).front };
  agent.kill();
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
