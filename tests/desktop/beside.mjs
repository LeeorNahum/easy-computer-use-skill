// Two copies of the program with servers of their own, both using the real keyboard at the same time, while the installed Easy Browser Use
// serves other agents. Each window has to get its own words and no others, and Easy Browser Use's windows stay out of every list.
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, helper, sleep, target, until, watcher } from './desk.mjs';
const out = {}, agents = [new Client(testEnv().env), new Client(testEnv().env)];
await Promise.all(agents.map((a) => a.init()));
const desk = helper(); await desk.ready;
try {
  const watch = watcher('beside'); await watch.ready();
  const wins = [await target(desk, 'wpf', 'Ecu First', 150, 120), await target(desk, 'wpf', 'Ecu Second', 700, 120)];
  const list = async (a) => (await a.call('list_windows')).structuredContent.windows;
  const ids = await Promise.all(agents.map(async (a, i) => (await list(a)).find((w) => w.title === ['Ecu First', 'Ecu Second'][i]).window));
  out.servers = new Set(await Promise.all(agents.map(async (a) => (await a.call('status')).structuredContent.server.pid))).size;
  const refs = await Promise.all(agents.map(async (a, i) => /\[(e\d+)\]/.exec(text(await a.call('find', { window: ids[i], query: 'Note' })))?.[1]));
  const began = Date.now(), words = [[], []], answers = [[], []];
  await Promise.all(agents.map(async (a, i) => {
    for (let n = 0; n < 6; n++) {
      const word = `${'pq'[i]}${n}${'pq'[i].repeat(40)} `; words[i].push(word);
      const r = await a.call('press_key', { ref: refs[i], text: word });
      answers[i].push(r.isError ? text(r).slice(0, 90) : r.structuredContent.state);
    }
  }));
  out.seconds = (Date.now() - began) / 1000;
  await sleep(500);
  out.answers = answers;
  out.windows = wins.map((w, i) => {
    const got = w.got().filter((e) => e.got === 'text').at(-1)?.detail ?? '';
    return { arrived: words[i].filter((word) => got.includes(word)).length, foreign: got.includes('qp'[i]), length: [got.length, words[i].join('').length] };
  });
  const theirs = (await desk.ask('test.browser')).length;
  const seen = (await list(agents[0])).filter((w) => /^Easy Browser Use [0-9a-f]{8}/.test(w.title)).length;
  out.easyBrowserUse = { itsWindows: theirs, inOurList: seen };
  const log = (await watch.stop()).filter((l) => l.t >= began);
  out.fronts = Object.entries(Object.groupBy(log.filter((l) => l.kind === 'front'), (l) => l.who.split('/')[0])).map(([who, all]) => `${who} ${all.length}`);
} catch (error) { out.error = error.stack; }
agents.forEach((a) => a.kill());
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
