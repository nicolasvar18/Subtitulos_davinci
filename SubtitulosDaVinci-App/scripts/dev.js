// Starts the app for development on this computer: `npm run dev`.

import fs from 'fs';
import path from 'path';
import { spawn } from 'child_process';
import { prepareRuntime, runtimeDir } from './runtime-libraries.mjs';

const FEATURES = {
  'darwin-arm64': 'mac-aarch',
  'darwin-x64': 'mac-x86_64',
  'win32-x64': 'windows',
  'linux-x64': 'linux',
};

const system = `${process.platform}-${process.arch}`;
const feature = FEATURES[system];
if (!feature) {
  console.error(`[SubtitulosDaVinci Dev] Unsupported platform: ${system}`);
  process.exit(1);
}

// The libraries that the installed app has next to it.
const env = { ...process.env };
if (feature !== 'mac-aarch') {
  if (!fs.existsSync(runtimeDir) || fs.readdirSync(runtimeDir).length === 0) await prepareRuntime();
  const onnxRuntime = fs.readdirSync(runtimeDir).find((name) => name.startsWith('libonnxruntime'));
  if (onnxRuntime) env.ORT_DYLIB_PATH ??= path.join(runtimeDir, onnxRuntime);
  if (feature === 'windows') {
    const name = Object.keys(env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
    env[name] = `${runtimeDir}${path.delimiter}${env[name] ?? ''}`;
  }
}

const args = ['tauri', 'dev', '--features', feature, '--', '--no-default-features'];
console.log(`[SubtitulosDaVinci Dev] ${system}: npx ${args.join(' ')}`);

// npx is a script on Windows, which only a shell can start.
const child = spawn('npx', args, { stdio: 'inherit', env, shell: process.platform === 'win32' });
child.on('close', (code) => process.exit(code ?? 1));
