#!/usr/bin/env node

// Builds the installers of one system and leaves them in SubtitulosDaVinci-App/installers/
// (gitignored) with their SHA-256:
//
//   macOS    SubtitulosDaVinci-<version>-macos-arm64.dmg or -macos-intel.dmg
//   Windows  SubtitulosDaVinci-<version>-windows-x64.exe
//   Linux    SubtitulosDaVinci-<version>-linux-x64.deb, .rpm and .AppImage
//
//   npm run installers                                    for this computer
//   npm run installers -- --target x86_64-apple-darwin    Intel, on any Mac
//
// The Linux packages have to be built on the oldest system they should run on: the
// workflow in .github/workflows/installers.yml uses Ubuntu 22.04. The AppImage has
// its own script, build-appimage.sh, which this one calls.

import crypto from 'crypto';
import fs from 'fs';
import os from 'os';
import path from 'path';
import { spawnSync } from 'child_process';
import { fileURLToPath } from 'url';
import { hostTriple, prepareRuntime } from './runtime-libraries.mjs';

const app = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const srcTauri = path.join(app, 'src-tauri');
const installers = path.join(app, 'installers');

const TARGETS = {
  'aarch64-apple-darwin': {
    preset: 'mac-aarch',
    bundles: 'app',
    label: 'macos-arm64',
    // What every Apple Silicon processor has, from the M1 on.
    env: { GGML_CPU_ARM_ARCH: 'armv8.4-a+dotprod+fp16' },
  },
  'x86_64-apple-darwin': {
    preset: 'mac-x86_64',
    bundles: 'app',
    label: 'macos-intel',
    config: {
      bundle: {
        macOS: {
          // What Microsoft built ONNX Runtime for.
          minimumSystemVersion: '13.4',
          frameworks: ['runtime/libonnxruntime.dylib'],
          entitlements: 'macos/intel.entitlements',
        },
      },
    },
  },
  'x86_64-pc-windows-msvc': {
    preset: 'windows',
    bundles: 'nsis',
    label: 'windows-x64',
    // Next to the program, where Windows looks for libraries first.
    config: { bundle: { resources: { 'resources/': 'resources/', 'runtime/*': './' } } },
  },
  'x86_64-unknown-linux-gnu': { preset: 'linux', bundles: 'deb,rpm', label: 'linux-x64' },
};

function run(command, args, options = {}) {
  console.log(`> ${command} ${args.join(' ')}`);
  const result = spawnSync(command, args, { stdio: 'inherit', cwd: app, ...options });
  if (result.status !== 0) throw new Error(`${command} failed: ${result.error ?? `exit code ${result.status}`}`);
}

function appVersion() {
  const read = (file) => JSON.parse(fs.readFileSync(path.join(app, file), 'utf8')).version;
  const version = read('package.json');
  if (read('src-tauri/tauri.conf.json') !== version) {
    throw new Error('package.json and tauri.conf.json have different versions: run npm run bump-version');
  }
  return version;
}

/** The only file with an extension in a folder of finished bundles. */
function bundle(folder, extension) {
  const found = fs.readdirSync(folder).filter((name) => name.endsWith(extension));
  if (found.length !== 1) throw new Error(`Expected one ${extension} in ${folder}, found: ${found.join(', ') || 'none'}`);
  return path.join(folder, found[0]);
}

function makeDiskImage(bundleDir, output) {
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'sdv-dmg-'));
  try {
    // ditto keeps the signature, links and permissions of the app.
    run('ditto', [bundle(path.join(bundleDir, 'macos'), '.app'), path.join(work, 'SubtitulosDaVinci.app')]);
    fs.symlinkSync('/Applications', path.join(work, 'Applications'));
    fs.copyFileSync(path.join(srcTauri, 'macos', 'Open me first.txt'), path.join(work, 'Open me first - Leer primero.txt'));
    run('hdiutil', ['create', '-volname', 'SubtitulosDaVinci', '-srcfolder', work, '-fs', 'HFS+', '-format', 'UDZO', '-ov', output]);
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

const args = process.argv.slice(2);
const host = hostTriple();
const target = args.includes('--target') ? args[args.indexOf('--target') + 1] : host;
const settings = TARGETS[target];
if (!settings) throw new Error(`SubtitulosDaVinci has no installer for ${target}. Known: ${Object.keys(TARGETS).join(', ')}`);
const version = appVersion();

await prepareRuntime(target);

const tauriArgs = ['tauri', 'build', '--bundles', settings.bundles];
if (target !== host) tauriArgs.push('--target', target);
if (settings.config) {
  // A file, because quotes don't survive the Windows shell.
  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'sdv-config-')), 'installer.conf.json');
  fs.writeFileSync(file, JSON.stringify(settings.config));
  tauriArgs.push('--config', file);
}
tauriArgs.push('--', '--no-default-features', '--features', settings.preset);
run('npx', tauriArgs, {
  // npx is a script on Windows, which only a shell can start.
  shell: process.platform === 'win32',
  env: {
    ...process.env,
    // Whisper would otherwise use every instruction of the computer that builds it,
    // and end with an error on an older one. This needs AVX2 on Intel and AMD.
    GGML_NATIVE: 'OFF',
    ...settings.env,
  },
});

fs.mkdirSync(installers, { recursive: true });
const release = path.join(process.env.CARGO_TARGET_DIR ?? path.join(srcTauri, 'target'), target === host ? '' : target, 'release');
const bundleDir = path.join(release, 'bundle');
const name = (extension) => path.join(installers, `SubtitulosDaVinci-${version}-${settings.label}${extension}`);
const made = [];
if (target.includes('apple')) {
  made.push(name('.dmg'));
  makeDiskImage(bundleDir, made[0]);
} else if (target.includes('windows')) {
  made.push(name('.exe'));
  fs.copyFileSync(bundle(path.join(bundleDir, 'nsis'), '.exe'), made[0]);
} else {
  made.push(name('.deb'), name('.rpm'), name('.AppImage'));
  fs.copyFileSync(bundle(path.join(bundleDir, 'deb'), '.deb'), made[0]);
  fs.copyFileSync(bundle(path.join(bundleDir, 'rpm'), '.rpm'), made[1]);
  run('bash', ['scripts/build-appimage.sh', made[0], made[2]]);
}

for (const file of made) {
  const hash = crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
  fs.writeFileSync(`${file}.sha256`, `${hash}  ${path.basename(file)}\n`);
  console.log(`${path.basename(file)}  ${(fs.statSync(file).size / 1e6).toFixed(1)} MB  ${hash}`);
}
