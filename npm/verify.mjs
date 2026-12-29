// Exercise both global installs from a local tarball on its target OS/CPU.
import assert from 'node:assert/strict';
import { execFile, execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import {
  copyFileSync, existsSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { promisify } from 'node:util';

if (process.argv.length !== 3) throw new Error('Pass a local Maglev .tgz path');
const archive = realpathSync(resolve(process.argv[2]));
const windows = process.platform === 'win32';
const home = realpathSync(mkdtempSync(join(tmpdir(), 'maglev install ')));
const bun = join(home, '.bun');
const npm = join(home, 'npm');
const env = {
  HOME: home, BUN_INSTALL: bun, BUN_INSTALL_CACHE_DIR: join(home, 'bun-cache'),
  npm_config_cache: join(home, 'npm-cache'),
};
if (windows) {
  Object.assign(env, {
    SystemRoot: process.env.SystemRoot, WINDIR: process.env.SystemRoot,
    ComSpec: join(process.env.SystemRoot, 'System32', 'cmd.exe'),
    PATHEXT: process.env.PATHEXT, TEMP: home, TMP: home, USERPROFILE: home,
    APPDATA: join(home, 'Roaming'), LOCALAPPDATA: join(home, 'Local'),
  });
}
const options = {
  cwd: home, env: { ...env, PATH: process.env.PATH }, encoding: 'utf8', timeout: 120000,
};
const execute = promisify(execFile);
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');

function install(manager, args) {
  const flags = [...args, '--offline', '--ignore-scripts', './maglev.tgz'];
  if (windows && manager === 'npm') {
    // Bypass npm.cmd so the supplied archive path never enters a shell.
    const cli = join(dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npm-cli.js');
    execFileSync(process.execPath, [cli, ...flags], options);
  } else {
    execFileSync(windows ? 'bun.exe' : manager, flags, options);
  }
}

async function runShim(command, args) {
  // Keep Node and Bun off PATH. Use absolute paths to the installed shims.
  const run = { ...options, env: { ...env, PATH: '' }, timeout: 30000 };
  if (windows && command.endsWith('.cmd')) {
    // The npm .cmd forwards %* to maglev.exe. Expand quoted variables once,
    // without interpolating paths into cmd syntax or enabling delayed expansion.
    const words = [command, ...args].map((value, i) => {
      assert.doesNotMatch(value, /["\r\n]/);
      run.env['MGL_ARG_' + i] = value;
      return '"%MGL_ARG_' + i + '%"';
    });
    const flags = ['/d', '/v:off', '/s', '/c', '"' + words.join(' ') + '"'];
    return (await execute(env.ComSpec, flags, { ...run, windowsVerbatimArguments: true })).stdout;
  }
  return (await execute(command, args, run)).stdout;
}

async function testTransfer(manager, run) {
  const queue = join(home, manager + ' queue with spaces');
  const cli = async (...args) => JSON.parse(await run('--state-dir', queue, '--json', ...args));
  assert.deepEqual(await cli('list'), []);
  const body = Buffer.from(Array.from({ length: 32768 }, (_, i) => i % 251));
  const output = join(home, manager + ' sample.bin');
  let requests = 0;
  const server = createServer((req, res) => {
    if (req.url !== '/sample.bin') return res.writeHead(404).end();
    requests++;
    res.writeHead(200, {
      'Content-Type': 'application/octet-stream', 'Content-Length': body.length, Connection: 'close',
    });
    res.end(body);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  try {
    const url = 'http://127.0.0.1:' + server.address().port + '/sample.bin';
    const job = await cli('download', url, '--output', output, '--segments', '1', '--sha256', sha256(body));
    assert.ok(requests > 0);
    assert.equal(job.state, 'complete');
    const status = await cli('status', String(job.id));
    assert.equal(status.id, job.id);
    assert.equal(status.protocol, 'http');
    assert.equal(status.state, 'complete');
    assert.equal(status.active, false);
    assert.deepEqual(readFileSync(output), body);
    assert.deepEqual(await cli('verify', String(job.id)), { verified: job.id });
  } finally {
    server.close();
    server.closeAllConnections();
  }
}

async function test(manager, prefix, args) {
  install(manager, args);
  const bin = windows && manager === 'npm' ? prefix : join(prefix, 'bin');
  const command = join(bin, windows ? (manager === 'npm' ? 'maglev.cmd' : 'maglev.exe') : 'maglev');
  // A Windows shim is a separate file. Hash the native package payload
  // independently and invoke the actual installer-generated launcher below.
  const modules = manager === 'bun' ? join(prefix, 'install', 'global', 'node_modules')
    : join(prefix, windows ? '' : 'lib', 'node_modules');
  const scope = join(modules, '@kaos599');
  const packages = readdirSync(scope).filter(name => name.startsWith('maglev-'));
  assert.equal(packages.length, 1);
  const pkg = join(scope, packages[0]);
  const read = name => readFileSync(join(pkg, name), 'utf8');
  const metadata = JSON.parse(read('package.json'));
  const build = JSON.parse(read('BUILD.json'));
  assert.equal(metadata.name, '@kaos599/' + packages[0]);
  assert.equal(metadata.bin.maglev, windows ? 'bin/maglev.exe' : 'bin/maglev');
  assert.deepEqual(metadata.os, [process.platform]);
  assert.deepEqual(metadata.cpu, [process.arch]);
  const cpu = { x64: 'x86_64', arm64: 'aarch64' }[process.arch];
  assert.ok(cpu);
  let suffix = '';
  if (process.platform === 'linux') {
    if (build.target === cpu + '-unknown-linux-musl') {
      // The static musl package works on both glibc and musl hosts.
      assert.equal(metadata.libc, undefined);
      suffix = '-musl';
    } else {
      assert.ok(process.report.getReport().header.glibcVersionRuntime);
      assert.deepEqual(metadata.libc, ['glibc']);
      assert.equal(build.target, cpu + '-unknown-linux-gnu');
      suffix = '-gnu';
    }
  } else {
    assert.equal(build.target, cpu + (windows ? '-pc-windows-msvc' : '-apple-darwin'));
  }
  assert.equal(metadata.name, '@kaos599/maglev-' + process.platform + '-' + process.arch + suffix);
  assert.equal(metadata.scripts, undefined);
  assert.equal(metadata.dependencies, undefined);
  assert.equal(metadata.optionalDependencies, undefined);
  assert.ok(existsSync(command), 'Missing installed command ' + command);
  assert.equal(sha256(readFileSync(join(pkg, metadata.bin.maglev))), build.sha256);
  if (!windows) assert.equal(sha256(readFileSync(command)), build.sha256);
  assert.match(read('LICENSE'), /GNU GENERAL PUBLIC LICENSE/);
  assert.match(read('NOTICE'), /MIT License/);
  const filename = metadata.name.slice(1).replace('/', '-') + '-' + metadata.version + '.tgz';
  assert.ok(read('README.md').includes(build.target));
  assert.ok(read('README.md').includes('npm install -g --ignore-scripts ./' + filename));
  assert.ok(read('README.md').includes('bun add -g --ignore-scripts ./' + filename));
  if (build.revision) {
    const notices = read('THIRD_PARTY.txt');
    assert.match(notices, /rqbit/);
    assert.match(notices, /Copyright \(c\) 2023 Andreas Fuchs/);
    assert.match(notices, /Copyright \(c\) 2022 Matias Rodriguez/);
    if (build.target.endsWith('-musl')) assert.match(notices, /Rich Felker/);
    assert.match(build.revision, /^[a-f0-9]{40}$/);
    assert.match(read('NOTICE'), /GPL-3.0-only/);
    const tar = windows ? join(env.SystemRoot, 'System32', 'tar.exe') : 'tar';
    const paths = execFileSync(tar, ['tzf', 'source.tar.gz'], { ...options, cwd: pkg }).split(/\r?\n/);
    const deps = execFileSync(tar, ['tf', 'dependencies.tar'], { ...options, cwd: pkg }).split(/\r?\n/);
    assert.ok(deps.includes('rust/COPYRIGHT-library.html'));
    assert.ok(deps.includes('rust/licenses/Apache-2.0.txt'));
    assert.ok(deps.some(p => p.startsWith('crates/ratatui-')));
    assert.ok(deps.some(p => p.startsWith('crates/aws-lc-sys-')));
    for (const file of ['Cargo.lock', 'crates/mgl-cli/src/main.rs', 'npm/pack.mjs']) {
      assert.ok(paths.includes('mgl-engine/' + file), 'Missing ' + file);
    }
  } else {
    assert.equal(metadata.private, true);
  }
  const run = (...params) => runShim(command, params);
  const contract = JSON.parse(await run('--json', 'describe'));
  assert.equal(contract.name, 'maglev');
  assert.equal(contract.schema, 1);
  for (const name of ['tui', 'search', 'download', 'sniff', 'preferences']) {
    assert.ok(contract.commands.some(c => c.name === name), 'Missing ' + name);
  }
  const version = (await run('--version')).trim();
  assert.equal(version, 'maglev ' + contract.version);
  assert.match(await run('tui', '--help'), /--downloads/);
  assert.equal(JSON.parse(await run('--json', 'sniff', 'https://example.org/test.m3u8',
    '--mime', 'application/vnd.apple.mpegurl')).stream, 'HLS');
  await testTransfer(manager, run);
  console.log(manager, metadata.name, build.target, version, 'HTTP bytes and verification OK');
}

try {
  // Match the documented relative installs and avoid Windows drive-letter
  // paths being interpreted as package URL schemes.
  copyFileSync(archive, join(home, 'maglev.tgz'));
  await test('npm', npm, ['install', '--global', '--prefix', npm, '--no-fund', '--no-audit', '--no-update-notifier']);
  await test('bun', bun, ['add', '--global']);
} finally {
  rmSync(home, { recursive: true, force: true, maxRetries: 3 });
}
