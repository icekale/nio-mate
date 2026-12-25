// Bridges newline-delimited JSON on stdin/stdout to the forked browser worker's IPC channel,
// so the Rust daemon can supervise the login sidecar with a simple line protocol.
import { fork } from 'node:child_process';

const child = fork(process.argv[2] ?? 'browser.cjs', [], { stdio: ['ignore', 'ignore', 'ignore', 'ipc'] });
let buffer = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', chunk => {
  buffer += chunk;
  const newline = buffer.indexOf('\n');
  if (newline >= 0) {
    const line = buffer.slice(0, newline).trim();
    buffer = buffer.slice(newline + 1);
    if (line) {
      try { child.send(JSON.parse(line)); } catch { /* ignore malformed input */ }
    }
  }
});
child.on('message', message => {
  process.stdout.write(JSON.stringify(message) + '\n');
  const type = (message as { type?: string })?.type;
  if (type === 'done' || type === 'failed') child.kill('SIGTERM');
});
child.on('error', () => process.exit(1));
child.on('close', code => process.exit(code ?? 0));
process.once('SIGTERM', () => child.kill('SIGTERM'));
