// A front helper that ends in the middle of real typing, and the server that starts next giving the front and the pointer back
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { program, testEnv } from '../program/fakes.mjs';
import { done, ends, helper, sleep, target, until, watcher } from './desk.mjs';
const out = [], eye = helper(), other = helper('front'); await Promise.all([eye.ready, other.ready]);
try {
  const cover = await target(eye, 'forms', 'Ecu Cover', 180, 130), w = await target(eye, 'wpf', 'Ecu Worked', 420, 260), third = await target(eye, 'forms', 'Ecu Third', 700, 420);
  const front = async (one) => (await eye.ask('test.window', { hwnd: one.hwnd })).front, watch = watcher('left'); await watch.ready();
  const pointer = () => { const at = watch.now().filter((l) => l.kind === 'pointer' || l.kind === 'start').at(-1); return [at.x, at.y]; };
  // hang: it runs over its time, is told to go and goes. kill: it is gone at once. elsewhere: somebody has gone to a third window since.
  for (const how of ['hang', 'kill', 'kill', 'elsewhere']) {
    await other.ask('front.show', { hwnd: cover.hwnd }); await sleep(900);
    const { env } = testEnv(), h = helper('front', env), was = pointer(); await h.ready;
    const step = h.request('front.input', { hwnd: w.hwnd, steps: [{ click: 'left', at: [w.rect[0] + 80, w.rect[1] + 80] }, { text: 'abc' }, { wait: 20_000 }], timeoutMs: how === 'hang' ? 3000 : 30_000 });
    const during = await until(async () => await front(w) && w.got().some((e) => e.got === 'text' && e.detail.endsWith('abc')), 8000, 30);
    let said; if (how === 'hang') { said = (await step).error?.code; await until(() => h.retired, 2000, 20); h.child.stdin.end(); } else h.child.kill();
    await h.gone; const left = existsSync(join(env.ECU_STATE_DIR, 'front.json'));
    if (how === 'elsewhere') { await other.ask('front.show', { hwnd: third.hwnd }); await sleep(200); }
    const next = spawn(program, ['mcp'], { env, stdio: ['pipe', 'ignore', 'ignore'] }), began = Date.now(); ends.push(() => next.stdin.end());
    const back = await until(() => front(cover), how === 'elsewhere' ? 2500 : 6000, 20), backMs = Date.now() - began; await sleep(300);
    out.push({ how, worked: !!during, said, record: left, back: !!back, backMs, right: how === 'elsewhere' ? !back && await front(third) : !!back, pointerBack: how === 'elsewhere' ? undefined : String(pointer()) === String(was), recordAfter: existsSync(join(env.ECU_STATE_DIR, 'front.json')) });
    next.stdin.end();
  }
} catch (error) { out.push(error.stack); }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
