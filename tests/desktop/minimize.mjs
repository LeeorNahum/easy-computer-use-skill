// Minimizing through the tool: the window in front hands the front to another one, which Windows chooses, and one behind changes nothing
import { Client, testEnv } from '../program/fakes.mjs';
import { done, ends, helper, sleep, target, watcher } from './desk.mjs';
const out = { front: [], behind: [] }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const next = await target(desk, 'forms', 'Ecu Next', 180, 130), w = await target(desk, 'wpf', 'Ecu Small', 420, 260); await sleep(500);
  const window = (await agent.call('list_windows')).structuredContent.windows.find((x) => x.title === 'Ecu Small').window;
  const watch = watcher('minimize'); await watch.ready();
  const see = async (one) => { const s = await desk.ask('test.window', { hwnd: one.hwnd }); return [s.front, s.minimized]; };
  for (let i = 0; i < 4; i++) for (const how of ['front', 'behind']) {
    await front.ask('front.show', { hwnd: next.hwnd }); await agent.call('manage_window', { window, action: 'restore' });
    if (how === 'front') await front.ask('front.show', { hwnd: w.hwnd });
    await sleep(500); await agent.call('manage_window', { window, action: 'minimize' }); await sleep(400);
    const [nextFront] = await see(next), [itsFront, minimized] = await see(w); 
    const now = watch.now().filter((l) => l.kind === 'front' || l.kind === 'start').at(-1), who = now.who ?? now.front, another = nextFront || (how === 'front' && who !== 'none');
    out[how].push(minimized && !itsFront && another ? 'right' : { minimized, nextFront, itsFront, who: who.replace(/\[.*/, '') });
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out));
await done();
process.exit(0);
