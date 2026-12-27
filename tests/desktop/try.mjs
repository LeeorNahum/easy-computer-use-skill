// Sends a few requests to a helper about one test window and prints every answer, to look into one thing.
//   node tests/desktop/try.mjs <forms|wpf|chromium> '<JSON list of [op, kind, name, params]>'
import { done, helper, page, sleep, target } from './desk.mjs';

const [kind, list] = process.argv.slice(2);
const desk = helper();
await desk.ready;
try {
  const w = kind === 'chromium' ? await page(desk) : await target(desk, kind, 'Ecu Try', 200, 150);
  const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130);
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  await sleep(1000);
  const first = await desk.request('ui.read', { hwnd: w.hwnd });
  console.log(`read ${first.result?.nodes.length} in ${first.result?.readMs} of ${first.took} ms`);
  w.heard();
  for (const [op, role, name, params] of JSON.parse(list)) {
    const node = role && first.result.nodes.find((n) => n.kind === role && (n.name ?? '') === name);
    const answer = await desk.request(op, { hwnd: w.hwnd, ...(node ? { target: node } : {}), ...params });
    await sleep(200);
    console.log(`${op} ${role ?? ''} ${name ?? ''} ${JSON.stringify(params)}: ${answer.took} ms\n   ${JSON.stringify(answer.result ?? answer.error).slice(0, 900)}\n   >> ${w.heard().filter((e) => !e.startsWith('visible')).join(' | ')}`);
  }
} catch (error) { console.log(error.stack); }
await done();
process.exit(0);
