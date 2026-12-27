// Cards dragged on a board: onto a column that takes them, and onto one that does not. The answer says "Done" only for the first.
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep } from './desk.mjs';

const client = new Client(testEnv().env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);

test('a drag is done only when what was dragged lies somewhere else', async () => {
  const w = await page(desk, { title: 'Ecu Board', file: 'board.html', size: [580, 460], at: [760, 420] });
  await sleep(1800);
  const window = (await client.call('list_windows')).structuredContent.windows.find((x) => x.title === 'Ecu Board').window;
  const ref = async (query) => /\[(e\d+)\]/.exec(text(await client.call('find', { window, query })))?.[1];
  const wrong = [];
  for (const [card, to] of [['Write', 'Doing'], ['Check', 'Closed'], ['Check', 'Doing'], ['Write', 'Todo'], ['Send', 'Closed'], ['Send', 'Doing']]) {
    const args = { ref: await ref(card), drag_to: await ref(to) };
    w.heard();
    const said = text(await client.call('click', args));
    await sleep(250);
    const dropped = w.heard().includes(`dropped ${card} on ${to}`), takes = to !== 'Closed';
    if (dropped !== takes || /\bDone\b/.test(said) !== dropped || /nothing shows whether it was dropped/.test(said) === dropped) wrong.push(`${card} on ${to}: ${dropped ? 'dropped' : 'not dropped'} >> ${said.slice(0, 200)}`);
  }
  assert.deepEqual(wrong, []);
});
