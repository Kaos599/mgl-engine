// Install a local tarball with each package manager in a disposable prefix.
// Run on a matching Unix host with Node, npm and Bun available on PATH.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';

if (process.argv.length !== 3) throw new Error('Pass a local Maglev .tgz path');
const archive = realpathSync(resolve(process.argv[2]));
const home = mkdtempSync(join(tmpdir(), 'maglev-install-'));
const bun = join(home, '.bun');
const npm = join(home, 'npm');
const options = {
  cwd: home,
  env: {
    PATH: process.env.PATH,
    HOME: home, BUN_INSTALL: bun, BUN_INSTALL_CACHE_DIR: join(home, 'bun-cache'),
    npm_config_cache: join(home, 'npm-cache'),
  },
  encoding: 'utf8',
  timeout: 120000,
};

function test(manager, prefix, args) {
  execFileSync(manager, [...args, '--offline', '--ignore-scripts', archive], options);
  const command = join(prefix, 'bin/maglev');
  const pkg = dirname(dirname(realpathSync(command)));
  const read = name => readFileSync(join(pkg, name), 'utf8');
  const metadata = JSON.parse(read('package.json'));
  const build = JSON.parse(read('BUILD.json'));
  assert.equal(metadata.bin.maglev, 'bin/maglev');
  assert.deepEqual(metadata.os, [process.platform]);
  assert.deepEqual(metadata.cpu, [process.arch]);
  if (process.platform === 'linux') {
    const glibc = process.report.getReport().header.glibcVersionRuntime;
    assert.deepEqual(metadata.libc, [glibc ? 'glibc' : 'musl']);
  }
  assert.equal(metadata.scripts, undefined);
  assert.equal(metadata.dependencies, undefined);
  assert.equal(metadata.optionalDependencies, undefined);
  assert.equal(createHash('sha256').update(readFileSync(command)).digest('hex'), build.sha256);
  assert.match(read('LICENSE'), /GNU GENERAL PUBLIC LICENSE/);
  assert.match(read('NOTICE'), /MIT License/);
  const filename = metadata.name.slice(1).replace('/', '-') + '-' + metadata.version + '.tgz';
  assert.ok(read('README.md').includes(build.target));
  assert.ok(read('README.md').includes('npm install -g --ignore-scripts ./' + filename));
  assert.ok(read('README.md').includes('bun add -g --ignore-scripts ./' + filename));
  if (build.revision) {
    assert.match(read('THIRD_PARTY.txt'), /rqbit/);
    const paths = execFileSync('tar', ['tzf', join(pkg, 'source.tar.gz')], options).split('\n');
    for (const file of ['Cargo.lock', 'crates/mgl-cli/src/main.rs', 'npm/pack.mjs']) {
      assert.ok(paths.includes('mgl-engine/' + file), 'Missing ' + file);
    }
  } else {
    assert.equal(metadata.private, true);
  }
  // An empty PATH also proves the installed executable needs no script runtime.
  const run = (...args) => execFileSync(command, args, {
    ...options, env: { HOME: home, PATH: '' }, timeout: 15000,
  });
  const contract = JSON.parse(run('--json', 'describe'));
  assert.equal(contract.name, 'maglev');
  assert.equal(contract.schema, 1);
  for (const command of ['tui', 'search', 'download', 'sniff', 'preferences']) {
    assert.ok(contract.commands.some(c => c.name === command), 'Missing ' + command);
  }
  assert.equal(run('--version').trim(), 'maglev ' + contract.version);
  assert.match(run('tui', '--help'), /--downloads/);
  assert.equal(JSON.parse(run('--json', 'sniff', 'https://example.org/test.m3u8',
    '--mime', 'application/vnd.apple.mpegurl')).stream, 'HLS');
  const queue = join(home, manager + ' queue with spaces');
  assert.deepEqual(JSON.parse(run('--state-dir', queue, '--json', 'list')), []);
  console.log(manager, metadata.name, build.target, run('--version').trim(), 'OK');
}

try {
  test('npm', npm, ['install', '--global', '--prefix', npm, '--no-fund', '--no-audit', '--no-update-notifier']);
  test('bun', bun, ['add', '--global']);
} finally {
  rmSync(home, { recursive: true, force: true });
}
