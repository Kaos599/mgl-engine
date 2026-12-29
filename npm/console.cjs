// Drive the Windows console through ConPTY with isolated state and no public queries.
const { spawn } = require('node-pty');
const { Terminal } = require('@xterm/headless');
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
// ConPTY repaints only changed cells. A cursor move can replace spaces or
// even part of a word. Match the visible screen after each write completes.
const screen = new Terminal({ cols: 96, rows: 28, allowProposedApi: true });
function visible() {
  const view = screen.buffer.active;
  return Array.from({ length: screen.rows }, (_, row) =>
    view.getLine(view.viewportY + row)?.translateToString(true)).join('\n');
}
const limit = setTimeout(() => {
  console.error('Missing console prompt', flow[0], visible());
  process.exit(1);
}, 60000);
terminal.onData(data => {
  screen.write(data, () => {
    if (flow.length && visible().includes(flow[0][0])) {
      const [prompt, key] = flow.shift();
      console.log('Found', prompt);
      terminal.write(key);
    }
  });
});
terminal.onExit(({exitCode}) => {
  clearTimeout(limit);
  // node-pty can retain a Windows helper thread after the child exited.
  // Always require a clean child exit and every expected screen.
  console.log('Maglev exit code', exitCode, 'remaining prompts', flow.length);
  process.exit(flow.length || exitCode !== 0 ? 1 : 0);
});
