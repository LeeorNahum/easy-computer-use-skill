// Clicking by a point of a picture: of a whole window, of one part, of a minimized window, beside another agent, and after a move.
//   ECU_KINDS="forms chromium"
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until } from './desk.mjs';

const { env } = testEnv();
const [client, other] = [new Client(env), new Client(env)];
after(async () => { client.kill(); other.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);
await other.init();

for (const kind of (process.env.ECU_KINDS ?? 'forms chromium').split(' ')) test(`${kind}: a point of a picture is clicked where the picture showed it`, async t => {
  const title = `Ecu Point ${kind}`;
  const w = kind === 'chromium' ? await page(desk, { title }) : await target(desk, kind, title, 200, 150);
  const cover = await target(desk, 'forms', `Ecu Over ${kind}`, 180, 130);
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300), 'the test window answers');
  await sleep(500);
  w.heard();
  const call = async (name, args, by = client) => {
    const result = await by.call(name, args);
    await sleep(300);
    const heard = w.heard().filter(e => !e.startsWith('visible'));
    t.diagnostic(`${kind} ${by === client ? '' : 'other agent '}${name} ${JSON.stringify(args)}: ${text(result).replaceAll('\n', ' | ').slice(0, 260)} >> ${heard.join(' | ')}`);
    return { text: text(result), data: result.structuredContent, error: result.isError === true, heard };
  };
  const saved = r => r.heard.filter(e => e.startsWith('click Save')).length;
  const listed = (await client.call('list_windows')).structuredContent.windows.find(x => x.title.startsWith(title));
  const window = listed.window;
  const save = (await desk.ask('ui.read', { hwnd: w.hwnd })).nodes.find(n => n.kind === 'button' && n.name === 'Save');
  const ref = (await call('find', { window, query: 'button "Save"' })).text.match(/\[(e\d+)\]/)[1];

  assert.match((await call('click', { window, at: [10, 10] })).text, /^NO_SCREENSHOT/);
  const whole = await call('screenshot', { window });
  const middle = [Math.round((save.box[0] + save.box[2]) / 2 - listed.place[0]), Math.round((save.box[1] + save.box[3]) / 2 - listed.place[1])];
  assert.equal(saved(await call('click', { window, at: middle })), 1, 'a point of the whole window');

  const part = await call('screenshot', { ref });
  assert.ok(part.data.width < whole.data.width);
  const inside = [Math.floor(part.data.width / 2), Math.floor(part.data.height / 2)];
  assert.equal(saved(await call('click', { window, at: inside })), 1, 'a point of one part');

  await call('screenshot', { window });
  await call('screenshot', { ref }, other);
  assert.equal(saved(await call('click', { window, at: middle })), 1, "beside another agent's picture of a part");

  await desk.ask('test.show', { hwnd: w.hwnd, how: 7 });
  await sleep(900);
  assert.match((await call('click', { window, at: middle })).text, /^WINDOW_MOVED/, 'the picture is from before it was minimized');
  await call('screenshot', { window });
  assert.equal(saved(await call('click', { window, at: middle })), 1, 'a point of a minimized window');

  await desk.ask('test.show', { hwnd: w.hwnd, how: 4 });
  await sleep(700);
  await call('screenshot', { window });
  await call('manage_window', { window, action: 'move', place: [260, 190] });
  assert.match((await call('click', { window, at: middle })).text, /^WINDOW_MOVED/);
});
