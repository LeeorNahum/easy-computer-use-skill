// How long reading takes for each way of fetching, over alternating runs.
//   node tests/desktop/speed.mjs <forms|wpf|chromium|explorer> [rows of a page] [runs]
import { done, explorer, helper, page, sleep, target } from './desk.mjs';

const [kind = 'forms', rows = '200', runs = '4'] = process.argv.slice(2);
const desk = helper();
await desk.ready;
try {
  const hwnd = kind === 'explorer' ? await explorer(desk, 'C:\\Windows') : (kind === 'chromium' ? await page(desk, { rows }) : await target(desk, kind, 'Ecu Speed', 200, 150)).hwnd;
  if (kind === 'chromium') { // covered, as it is for an agent
    const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130);
    await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  }
  await sleep(1500);
  const took = { each: [], together: [], whole: [] }, held = {};
  for (let run = 0; run <= Number(runs); run++) for (const fetch of Object.keys(took)) {
    const r = await desk.request('ui.read', { hwnd, fetch, max: 20000, timeoutMs: 15000 });
    held[fetch] = r.ok ? `${r.result.nodes.length} elements${r.result.why ? ` (${r.result.why})` : ''}` : r.error.code;
    if (run) took[fetch].push(r.result?.readMs ?? NaN); // the first run only warms up
  }
  for (const [fetch, ms] of Object.entries(took)) console.log(`${kind} ${fetch}: ${held[fetch]}, ${ms.join(' ')} ms`);
} catch (error) { console.log(error.stack); }
await done();
process.exit(0);
