// open_app: Terminal starts in the folder asked for, another Store app says that it takes none, and what opens stays behind the window in
// front, also when the app brings itself forward some seconds later.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { closeTabs, done, ends, folder, helper, sleep, target, until, watcher } from './desk.mjs';
const out = { opened: [] }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
const say = async (name, args) => { const r = await agent.call(name, args); return { error: r.isError === true, said: text(r).replace(/\s+/g, ' ').slice(0, 200), data: r.structuredContent }; };
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 200, 140), work = join(folder, 'my work'); mkdirSync(work);
  const watch = watcher('open'); await watch.ready();
  const inFront = async () => (await desk.ask('test.window', { hwnd: cover.hwnd })).front;
  for (const [name, more] of [['Terminal', { folder: work }], ['Terminal', { folder: work, arguments: ['-w', 'new', 'cmd.exe', '/k', 'cd > where.txt'] }], ['Calculator', { new_window: true }], ['Paint', { new_window: true }], [folder, {}], ...['note 1', 'note 2', 'note 3'].map((n) => { const file = join(folder, `ecu ${n}.txt`); writeFileSync(file, n); return ['C:\\Windows\\System32\\notepad.exe', { arguments: [file] }]; })]) {
    await front.ask('front.show', { hwnd: cover.hwnd }); await sleep(600);
    const from = watch.now().filter((l) => l.kind === 'front').length, r = await say('open_app', { name, ...more }), at = [await inFront()];
    for (const wait of [1000, 2500]) { await sleep(wait); at.push(await inFront()); }
    const one = { name: name === folder ? 'a folder' : name, said: r.said.replaceAll(folder, '...'), behind: at, frontChanges: watch.now().filter((l) => l.kind === 'front').length - from };
    if (more.folder && !more.arguments) { await say('press_key', { window: r.data.window, text: 'cd > typed.txt' }); await say('press_key', { window: r.data.window, key: 'Enter' }); const file = join(work, 'typed.txt'); one.startedThere = !!await until(() => existsSync(file), 4000) && (/my work/.test(readFileSync(file, 'utf8')) || 'the file is there'); }
    if (more.folder && more.arguments) { const file = join(work, 'where.txt'); one.startedThere = !!await until(() => existsSync(file) && /my work/.test(readFileSync(file, 'utf8')), 4000); }
    if (/notepad/.test(name)) one.tabsClosed = await closeTabs(agent, r.data.window, ['ecu note 1.txt', 'ecu note 2.txt', 'ecu note 3.txt']);
    out.opened.push(one); await say('manage_window', { window: r.data.window, action: 'close' }); await sleep(700);
  }
  out.storeAppWithFolder = (await say('open_app', { name: 'Calculator', folder: work, new_window: true })).said;
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
