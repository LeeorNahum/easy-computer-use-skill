// The program under test, an environment that keeps it away from the real one, and an MCP client over it. Build the program first (cargo build in program/), or name
// one with ECU_PROGRAM.
import { execFileSync, spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** Whoever runs a desktop test can end it at its next call, by a file with this name, when somebody else needs the desktop */
export const goOn = () => { if (process.env.ECU_STOP && existsSync(process.env.ECU_STOP)) throw new Error('a window that is not of this test has the front, so the test ends here'); };

const here = dirname(fileURLToPath(import.meta.url));
export const repo = dirname(dirname(here));
const exe = process.platform === 'win32' ? 'easy-computer-use.exe' : 'easy-computer-use';
export const program = process.env.ECU_PROGRAM ?? join(process.env.CARGO_TARGET_DIR ?? join(repo, 'program', 'target'), 'debug', exe);
if (!existsSync(program)) throw new Error(`No program at ${program}. Run cargo build in program/ first.`);
export const VERSION = execFileSync(program, ['--version'], { encoding: 'utf8' }).trim().split(' ').at(-1);

// Which agent a harness says it starts this for. Tests say that themselves, whoever runs them.
export const nobody = { CLAUDE_CODE_SESSION_ID: '', CLAUDE_PID: '', CODEX_THREAD_ID: '' };

// Every folder testEnv made in this test file, so removeTestDirs can take them away
const made = [];

export function testEnv(extra = {}) {
  const base = process.env.ECU_TEST_ROOT ?? tmpdir();
  mkdirSync(base, { recursive: true });
  const dir = mkdtempSync(join(base, 'ecu-test-'));
  made.push(dir);
  const env = {
    ...process.env, ...nobody,
    ECU_STATE_DIR: join(dir, 'state'),
    ECU_PIPE: `\\\\.\\pipe\\ecu-test-${randomBytes(6).toString('hex')}`,
    ECU_FAST: '1',
    ECU_STRUCTURED_CONTENT: '1', // the tests read results as data
    ECU_IDLE_EXIT_MS: '4000', // a test server left behind leaves by itself
    ECU_UPDATE: 'off', // no test server ever asks GitHub for a release
    ...extra,
  };
  return { dir, env };
}

// Removes every folder testEnv made, once the processes using them are stopped. A process still letting go of a file
// gets a few retries.
export function removeTestDirs() {
  for (const dir of made.splice(0)) {
    try { rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch {}
  }
}

// Everything a test starts, so teardown stops it even when an assertion fails first
export const started = new Set();

// An MCP client over one session of the program: the one under test, or the installed copy for install tests
export class Client {
  constructor(env, file = program, args = ['mcp']) {
    started.add(this);
    this.child = spawn(file, args, { env, stdio: ['pipe', 'pipe', 'pipe'] });
    this.next = 1;
    this.pending = new Map();
    let buffer = '';
    this.child.stdout.setEncoding('utf8');
    this.child.stdout.on('data', chunk => {
      buffer += chunk;
      let nl;
      while ((nl = buffer.indexOf('\n')) >= 0) {
        const line = buffer.slice(0, nl); buffer = buffer.slice(nl + 1);
        const message = JSON.parse(line);
        const done = this.pending.get(message.id);
        if (done) { this.pending.delete(message.id); done(message); }
      }
    });
  }
  request(method, params) {
    const id = this.next++;
    return new Promise(resolve => {
      this.pending.set(id, resolve);
      this.child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
    });
  }
  async init(name = 'test') {
    const r = await this.request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name, version: '0' } });
    this.child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' })}\n`);
    return r;
  }
  // thread is the agent as Codex names it with each call
  async call(name, args = {}, thread) {
    goOn();
    const r = await this.request('tools/call', { name, arguments: args, ...(thread ? { _meta: { threadId: thread } } : {}) });
    return r.result;
  }
  kill() { this.child.kill(); }
}

export const text = result => result.content.map(c => c.text ?? '').join('\n');
