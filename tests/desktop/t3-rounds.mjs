// How often a shortcut arrives in the real T3 Code while it is covered and while it is minimized, and whether the window is as before
// after each. The order is compared only with windows that were there before and after, since other programs open and close theirs.
import { done, pastFirstPage, helper, sleep, t3code, target, until } from './desk.mjs';
const rounds = Number(process.argv[2] ?? 8), out = { covered: [], minimized: [], changed: [] };
try {
  const desk = helper(); await desk.ready;
  const cover = await target(desk, 'forms', 'Ecu Cover', 40, 40);
  await desk.ask('test.place', { hwnd: cover.hwnd, rect: [0, 0, 1900, 1000] }); await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  const { hwnd } = await t3code(desk);
  const read = async () => (await desk.ask('ui.read', { hwnd })).nodes;
  const open = async () => (await read()).some((n) => n.name === 'Search commands, projects, and threads...');
  await pastFirstPage(desk, hwnd);
  const look = async () => { const { title, class: _, page: __, place, above, below, ...w } = await desk.ask('test.window', { hwnd }); return { w: JSON.stringify(w), above, below }; };
  const same = (x, y, minimized) => {
    if (x.w !== y.w) return `${x.w} became ${y.w}`;
    const [over, under] = [x.above.filter((h) => y.below.includes(h)), x.below.filter((h) => y.above.includes(h))];
    return !minimized && over.length + under.length ? `now over ${over.length} windows that lay over it, and under ${under.length} others` : '';
  };
  for (const how of ['covered', 'minimized']) {
    if (how === 'minimized') { await desk.ask('test.show', { hwnd, how: 7 }); await sleep(900); }
    const before = await look();
    for (let n = 0; n < rounds; n++) {
      const sent = await desk.request('ui.post', { hwnd, do: 'key', key: 'Control+K' });
      const seen = await until(open, 2500, 150);
      out[how].push(`${sent.ok ? '' : sent.error.code} ${seen ? 'seen' : 'NOT SEEN'}`.trim());
      if (seen) { await desk.request('ui.post', { hwnd, do: 'key', key: 'Escape' }); if (!await until(async () => !(await open()), 2500, 150)) out[how].push('Escape NOT SEEN'); }
      const now = await look(), why = same(before, now, how === 'minimized');
      if (why) out.changed.push([how, n, why]);
    }
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
