// Stage each native npm package separately. Never publish from this script.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync,
  rmSync, writeFileSync,
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const here = dirname(fileURLToPath(import.meta.url));
const root = dirname(here);
const dist = join(here, 'dist');
const template = JSON.parse(readFileSync(join(here, 'package.json'), 'utf8'));
const platforms = {
  'linux-x64-musl': 'x86_64-unknown-linux-musl',
  'linux-arm64-musl': 'aarch64-unknown-linux-musl',
  'darwin-x64': 'x86_64-apple-darwin',
  'darwin-arm64': 'aarch64-apple-darwin',
  'win32-x64': 'x86_64-pc-windows-msvc',
  'win32-arm64': 'aarch64-pc-windows-msvc',
};

function run(command, args, cwd = root) {
  return execFileSync(command, args, { cwd, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }).trim();
}

// Catch common artifact mix-ups without executing a supplied binary.
function verifyHeader(bytes, os, cpu) {
  const arm = cpu === 'arm64';
  if (os === 'linux') {
    return bytes.readUInt32BE() === 0x7f454c46 && bytes[4] === 2 && bytes[5] === 1
      && bytes.readUInt16LE(18) === (arm ? 183 : 62)
      && !bytes.includes('/ld-musl-') && !bytes.includes('/ld-linux-');
  }
  if (os === 'darwin') {
    return bytes.readUInt32LE() === 0xfeedfacf
      && bytes.readUInt32LE(4) === (arm ? 0x0100000c : 0x01000007);
  }
  const offset = bytes.readUInt32LE(0x3c);
  return bytes.readUInt16LE() === 0x5a4d && bytes.readUInt32LE(offset) === 0x4550
    && bytes.readUInt16LE(offset + 4) === (arm ? 0xaa64 : 0x8664);
}

function pack(name, binary, revision) {
  const [os, cpu] = name.split('-');
  const bytes = readFileSync(binary);
  if (bytes.length < 64 || !verifyHeader(bytes, os, cpu)) {
    throw new Error('Binary header does not match ' + name);
  }
  const exe = os === 'win32' ? 'bin/maglev.exe' : 'bin/maglev';
  const manifest = {
    ...template,
    name: template.name + '-' + name,
    description: template.description + ' Native build for ' + name + '.',
    keywords: [...template.keywords, os, cpu],
    private: !revision,
    os: [os], cpu: [cpu],
    bin: { maglev: exe },
    files: ['bin', 'LICENSE', 'NOTICE', 'THIRD_PARTY.txt', 'source.tar.gz', 'dependencies.tar', 'BUILD.json'],
    publishConfig: { access: 'public' },
  };
  if (!revision) manifest.version += '-smoke';
  const stage = mkdtempSync(join(dist, 'stage-'));
  try {
    mkdirSync(join(stage, 'bin'));
    writeFileSync(join(stage, exe), bytes);
    chmodSync(join(stage, exe), 0o755);
    copyFileSync(join(root, 'LICENSE'), join(stage, 'LICENSE'));
    writeFileSync(join(stage, 'NOTICE'), readFileSync(join(here, 'NOTICE'), 'utf8')
      + '\n' + readFileSync(join(root, 'crates/mgl-search/NOTICE'), 'utf8'));
    const writeJson = (file, obj) => writeFileSync(join(stage, file), JSON.stringify(obj, null, 2) + '\n');
    writeJson('package.json', manifest);
    writeJson('BUILD.json', { revision, target: platforms[name],
      modified: revision && run('git', ['show', '-s', '--format=%cI', revision]),
      compiler: run('rustc', ['-V']),
      sha256: createHash('sha256').update(bytes).digest('hex') });
    const filename = manifest.name.slice(1).replace('/', '-') + '-' + manifest.version + '.tgz';
    const readme = readFileSync(join(here, 'README.md'), 'utf8')
      .replaceAll(/kaos599-maglev-linux-x64-musl-[\w.+-]+\.tgz/g, filename)
      .replaceAll('x86_64-unknown-linux-musl', platforms[name]);
    if (revision) {
      run('git', ['archive', '--format=tar.gz', '--prefix=mgl-engine/', '--output=' +
        join(stage, 'source.tar.gz').replaceAll('\\', '/'), revision]);
      console.log(run(process.platform === 'win32' ? 'python' : 'python3',
        [join(here, 'sources.py'), stage, platforms[name]]));
      writeFileSync(join(stage, 'README.md'), readme);
    } else {
      writeFileSync(join(stage, 'README.md'),
        '# Local packaging test only\n\nDo not distribute.\n\n' + readme.split('## First session')[0]);
    }
    for (const file of readdirSync(stage)) {
      chmodSync(join(stage, file), file === 'bin' ? 0o755 : 0o644);
    }
    const windows = process.platform === 'win32';
    const npm = join(dirname(process.execPath), 'node_modules/npm/bin/npm-cli.js');
    const [result] = JSON.parse(run(windows ? process.execPath : 'npm', [
      ...(windows ? [npm] : []),
      'pack', '--offline', '--no-update-notifier', '--cache', join(here, '.cache', 'npm'),
      '--ignore-scripts', '--json', '--pack-destination', dist,
    ], stage));
    const entry = result.files.find(f => f.path === exe);
    if (!entry || (os !== 'win32' && !(entry.mode & 0o111))) throw new Error('Package lost the executable mode');
    console.log(join(dist, result.filename));
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
}

const { values } = parseArgs({ options: {
  binary: { type: 'string', multiple: true }, smoke: { type: 'boolean' },
} });
if (!values.binary?.length) throw new Error('Pass --binary linux-x64-musl=/path/to/maglev [--smoke]');
const binaries = new Map();
for (const pair of values.binary) {
  const sep = pair.indexOf('=');
  const name = pair.slice(0, sep);
  if (sep < 1 || !Object.hasOwn(platforms, name) || binaries.has(name) || !pair.slice(sep + 1)) {
    throw new Error('Expected one binary per target. Available targets are ' + Object.keys(platforms).join(', '));
  }
  binaries.set(name, resolve(pair.slice(sep + 1)));
}
if (!values.smoke && run('git', ['status', '--porcelain', '--untracked-files=normal'])) {
  throw new Error('Pack a clean committed tree matching your binaries. For local tests only, add --smoke.');
}
const revision = values.smoke ? null : run('git', ['rev-parse', 'HEAD']);
mkdirSync(dist, { recursive: true });
for (const [name, binary] of binaries) pack(name, binary, revision);
