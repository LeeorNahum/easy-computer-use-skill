// A minimized WPF window, whose app does not let it be put out of sight, worked through the tools. What arrived is in its own log.
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, helper, sleep, target, until, watcher } from './desk.mjs';
const out = { steps: [] }, agent = new Client(testEnv().env); await agent.init();
const desk = helper(), front = helper('front'); await desk.ready; await front.ready;
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160), w = await target(desk, 'wpf', 'Ecu Wpf', 300, 200);
  await sleep(800); await front.ask('front.show', { hwnd: cover.hwnd });
  await desk.ask('test.show', { hwnd: w.hwnd, how: 7 }); await sleep(800);
  const watch = watcher('wpfmini'); await watch.ready();
  const state = async () => { const s = await desk.ask('test.window', { hwnd: w.hwnd }); return JSON.stringify([s.look, s.alpha, s.minimized, s.enabled]); };
  const before = await state(), window = (await agent.call('list_windows')).structuredContent.windows.find((x) => x.title === 'Ecu Wpf').window;
  const step = async (name, args, wanted) => {
    const from = w.got().length, fronts = watch.now().filter((l) => l.kind === 'front').length, r = await agent.call(name, { window, ...args });
    const came = wanted ? await until(() => w.got().slice(from).filter(wanted).length, 1200) : '-';
    await sleep(1700);
    const moved = watch.now().filter((l) => l.kind === 'front').slice(fronts);
    out.steps.push([name, `front ${moved.map((l) => `${l.t - moved[0].t} ms ${l.who}`).join(' -> ') || 'kept'}`, JSON.stringify(args), `arrived ${came || 0}`, await state() === before ? 'as before' : await state(), text(r).replace(/\s+/g, ' ').slice(0, 140)]);
  };
  await step('read_window', {});
  await step('click', { text: 'Save' }, (e) => e.got === 'click');
  await step('click', { text: 'Bold' }, (e) => e.got === 'check');
  await step('fill', { fields: [{ text: 'Note', value: 'filled' }] }, (e) => e.got === 'text' && e.detail === 'filled');
  await step('press_key', { key: 'F8' }, (e) => e.got === 'key' && e.detail === 'F8');
  await step('screenshot', {});
  out.front = watch.now().filter((l) => l.kind === 'front').map((l) => l.who.split('/')[0]);
} catch (error) { out.error = error.stack; }
agent.kill();
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
