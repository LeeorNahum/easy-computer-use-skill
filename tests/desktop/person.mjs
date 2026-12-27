// A person who starts to type before and during a step with the real keyboard, played by a request only a debug build has. And the lock
// shared with Easy Browser Use, held by a program that stands in for it.
import { spawn } from 'node:child_process';
import { done, helper, sleep, target } from './desk.mjs';
const out = {};
const front = helper('front'); await front.ready;
try {
  const cover = await target(front, 'forms', 'Ecu Cover', 200, 120), w = await target(front, 'forms', 'Ecu Typed', 230, 150);
  await sleep(900);
  await front.ask('front.show', { hwnd: cover.hwnd });
  const inFront = async () => (await front.ask('test.window', { hwnd: cover.hwnd })).front;
  const note = [w.rect[0] + 60, w.rect[1] + 80], type = (text, more) => front.request('front.input', { hwnd: w.hwnd, steps: [{ click: 'left', at: note }, { text }], ...more });
  const texts = () => w.got().filter((e) => e.got === 'text').at(-1)?.detail ?? '';
  const tell = (r) => r.ok ? { ok: true, ...r.result.input } : { code: r.error.code, message: r.error.message, unsure: !!r.error.data?.outcomeUnknown, took: r.took };

  // Somebody types the whole time, and already did before the step was asked for
  await front.ask('front.touch', {});
  const busy = setInterval(() => front.request('front.touch'), 150);
  out.busy = tell(await type('never', { patience: 1500 })); out.busyArrived = texts();
  clearInterval(busy);
  // They stop, and the step begins after a pause
  const waited = performance.now(); out.after = tell(await type('one')); out.afterMs = Math.round(performance.now() - waited); out.afterArrived = texts();
  // They begin in the middle of it
  await sleep(900);
  const long = type('x'.repeat(3000)); await sleep(260); await front.ask('front.touch', {});
  out.during = tell(await long); await sleep(500); out.duringArrived = texts().length; out.frontBack = await inFront();
  // An action that runs in the window while it has the front, as in Chrome, and somebody who begins to type meanwhile. Then the same alone.
  out.act = {};
  for (const touched of [true, false]) {
    await sleep(900); await front.ask('front.show', { hwnd: cover.hwnd }); await sleep(100);
    const act = front.request('front.input', { hwnd: w.hwnd, steps: [{ act: 'test.wait', params: { ms: 2000 } }] }), from = performance.now();
    await sleep(900); const had = !(await inFront());
    let touchedAt; if (touched) { await front.ask('front.touch', {}); touchedAt = performance.now(); }
    while (!(await inFront()) && performance.now() - from < 5000) await sleep(5);
    const backAt = performance.now(), r = await act; await sleep(300);
    out.act[touched ? 'somebody' : 'nobody'] = { had, ok: r.ok || r.error.code, backAfterMs: Math.round(backAt - (touchedAt ?? from)), stays: await inFront(), person: r.result?.input.person };
  }
  // Easy Browser Use has the desktop
  await sleep(900);
  const other = spawn('powershell.exe', ['-NoProfile', '-Command', "$m = New-Object Threading.Mutex($false, 'Local\\easy-browser-use-helper-desktop'); [void]$m.WaitOne(); 'held'; Start-Sleep 3; $m.ReleaseMutex(); 'free'; Start-Sleep 1"], { windowsHide: true });
  await new Promise((r) => other.stdout.once('data', r));
  const began = performance.now(), before = texts().length; const step = type('two');
  await sleep(1500); out.heldArrived = texts().length - before;
  out.lock = tell(await step); out.lockMs = Math.round(performance.now() - began);
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
