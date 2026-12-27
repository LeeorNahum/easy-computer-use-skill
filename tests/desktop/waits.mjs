// One agent's call is held by an app. How long do the others wait, and is everything they do heard?
//   node waits.mjs left [forms|wpf]   a click leaves an empty field, and the app shows a message that waits for its answer
//   node waits.mjs typed    the same by the real keyboard, which has the desktop meanwhile
//   node waits.mjs away     the person's window stops answering just when the front goes back to it
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, ends, helper, lines, sleep, target, until } from './desk.mjs';
const [scene = 'left', kind = 'forms'] = process.argv.slice(2), env = testEnv({ ECU_TRACE: process.env.ECU_TRACE ?? '' }).env, agent = new Client(env), other = new Client(env), third = new Client(env), eye = helper(), hand = helper('front'), out = { scene, kind, calls: {} };
ends.push(() => agent.kill(), () => other.kill(), () => third.kill()); await Promise.all([agent.init(), other.init(), third.init(), eye.ready, hand.ready]);
const timed = async (name, call) => { const from = Date.now(), r = await call; out.calls[name] = { ms: Date.now() - from, said: text(r).replace(/\s+/g, ' ').slice(0, 170), error: !!r.isError }; return r; };
try {
  const asks = await target(eye, kind, 'Ecu Asks', 760, 60, 'Asks'), beside = await target(eye, 'forms', 'Ecu Beside', 1200, 520), cover = await target(eye, 'forms', 'Ecu Cover', 700, 40); await eye.ask('test.place', { hwnd: cover.hwnd, rect: [700, 40, 560, 420] });
  // The app was really in front, with its focus in the empty field, and then got covered
  for (const one of [beside, asks, cover]) { await hand.ask('front.show', { hwnd: one.hwnd }); await sleep(500); }
  const id = async (who, title) => (await who.call('list_windows')).structuredContent.windows.find((w) => w.title === title)?.window, A = await id(agent, 'Ecu Asks'), E = await id(agent, 'Ecu Asks other'), S = await id(agent, 'Ecu Beside');
  // Both others have looked before, so that only the act itself is timed
  await other.call('read_window', { window: E }); await third.call('read_window', { window: S });
  if (scene === 'away') cover.hang();
  const first = timed('first', scene === 'left' ? agent.call('click', { window: A, text: 'Save' }) : scene === 'typed' ? agent.call('press_key', { ref: /\[(e\d+)\] textbox "Second"/.exec(text(await agent.call('find', { window: A, query: 'Second' })))[1], text: 'x', real: true }) : agent.call('press_key', { window: S, text: 'x', real: true }));
  // The others come once the first one is held. The real keyboard waits a moment before it begins.
  if (scene !== 'away') await until(() => asks.got().some((e) => e.got === 'asks'), 8000, 30); await sleep(scene === 'away' ? 1000 : 300);
  await Promise.all([timed('sameApp', other.call('click', { window: E, text: 'Else' })), sleep(300).then(() => timed('realElsewhere', third.call('click', { window: S, text: 'Save', real: true })))]);
  if (scene !== 'away') {
    const M = await until(() => id(third, 'Ecu Asks asks'), 3000, 200); out.asked = !!M;
    if (M) await timed('answer', third.call('click', { window: M, text: 'OK' }));
  }
  await first; await sleep(scene === 'away' ? 11_000 : 900);
  const heard = (all) => all.filter((e) => e.got === 'click').map((e) => e.detail).join(' ');
  out.heard = { asks: heard(asks.got()), beside: heard(beside.got()) }; out.app = asks.got().map((e) => e.got).join(' '); const windows = { cover, asks, beside }; out.front = 'another'; for (const [name, one] of Object.entries(windows)) if ((await eye.ask('test.window', { hwnd: one.hwnd })).front) out.front = name; out.longest = Math.max(...Object.values(out.calls).map((c) => c.ms));
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
