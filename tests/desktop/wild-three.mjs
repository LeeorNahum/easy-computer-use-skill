// Three quiet random runs side by side, one of each kind, as three agents at work at once. Each has a server of its own, and they share the
// desktop, the real mouse and the real keyboard.
//   node wild-three.mjs <seed> [seconds] [more words for wild.mjs]
import { spawn } from 'node:child_process';
import { join } from 'node:path';
const [seed = '1', seconds = '60', ...more] = process.argv.slice(2);
const said = await Promise.all(['forms', 'wpf', 'page'].map((kind) => new Promise((r) => {
  let all = ''; const child = spawn(process.execPath, [join(import.meta.dirname, 'wild.mjs'), kind, seed, seconds, 'calm', ...more], { stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  for (const from of [child.stdout, child.stderr]) from.setEncoding('utf8').on('data', (t) => { all += t; }); child.on('exit', () => r(all));
})));
console.log(said.join(''));
process.exit(0);
