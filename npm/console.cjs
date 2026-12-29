// Drive the Windows console through ConPTY with isolated state and no public queries.
const { spawn } = require('node-pty');
const { mkdtempSync } = require('node:fs');
const { resolve, join } = require('node:path');
const { tmpdir } = require('node:os');
const home = mkdtempSync(join(tmpdir(), 'maglev-console-'));
const terminal = spawn(resolve(process.argv[2]), ['tui', '--no-motion', '--external-worker'],
  { cwd: home, cols: 96, rows: 28, env: { ...process.env, MGL_STATE_DIR: home } });
const flow = [
  ['Search or browse', '?'], ['Keyboard guide', '?'],
  ['Search or browse', '\t'], ['No transfers', ','],
  ['Parallel downloads', 'q'],
];
let output = '';
const limit = setTimeout(() => {
  console.error('Missing console prompt', flow[0], JSON.stringify(output.slice(-1000)));
  terminal.kill();
  process.exitCode = 1;
}, 60000);
terminal.onData(data => {
  output += data;
  const text = output.replace(/\x1b\[[0-9;?]*[a-zA-Z]/g, '');
  if (flow.length && text.includes(flow[0][0])) {
    const [prompt, key] = flow.shift();
    console.log('Found', prompt);
    output = '';
    terminal.write(key);
  }
});
terminal.onExit(({exitCode}) => {
  clearTimeout(limit);
  if (flow.length || exitCode) process.exitCode = 1;
});
