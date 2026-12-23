#!/usr/bin/env node

// Puts the libraries that the installers carry as files in src-tauri/runtime/
// (gitignored):
//
//   Linux        libonnxruntime.so     from Microsoft; needs glibc 2.27, while the one
//                                      that `ort` would build in needs glibc 2.38
//   Intel Macs   libonnxruntime.dylib  from Microsoft; there is none to build in
//   Windows      DirectML.dll          from Microsoft; Windows brings an older one
//                msvcp140.dll, ...     Visual C++, so that nobody has to install it
//
// Apple Silicon needs nothing: everything is built in.
//
//   node scripts/runtime-libraries.mjs [target triple]

import crypto from 'crypto';
import fs from 'fs';
import os from 'os';
import path from 'path';
import { spawnSync } from 'child_process';
import { fileURLToPath, pathToFileURL } from 'url';

const srcTauri = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri');
export const runtimeDir = path.join(srcTauri, 'runtime');

const ONNX_RUNTIME = {
  'x86_64-unknown-linux-gnu': {
    url: 'https://github.com/microsoft/onnxruntime/releases/download/v1.24.2/onnxruntime-linux-x64-1.24.2.tgz',
    sha256: '43725474ba5663642e17684717946693850e2005efbd724ac72da278fead25e6',
    member: 'onnxruntime-linux-x64-1.24.2/lib/libonnxruntime.so.1.24.2',
    name: 'libonnxruntime.so',
  },
  // The last version Microsoft made for Intel Macs.
  'x86_64-apple-darwin': {
    url: 'https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/onnxruntime-osx-x86_64-1.23.2.tgz',
    sha256: 'd10359e16347b57d9959f7e80a225a5b4a66ed7d7e007274a15cae86836485a6',
    member: 'onnxruntime-osx-x86_64-1.23.2/lib/libonnxruntime.1.23.2.dylib',
    name: 'libonnxruntime.dylib',
  },
};

// The version ONNX Runtime 1.24.2 was made with.
const DIRECTML = {
  url: 'https://www.nuget.org/api/v2/package/Microsoft.AI.DirectML/1.15.4',
  sha256: '4e7cb7ddce8cf837a7a75dc029209b520ca0101470fcdf275c1f49736a3615b9',
  member: 'bin/x64-win/DirectML.dll',
  name: 'DirectML.dll',
};

const VISUAL_CPP = ['msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll'];

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { encoding: 'utf8', maxBuffer: 1 << 26, ...options });
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(' ')} failed: ${result.error ?? result.stderr ?? result.status}`);
  }
  return result.stdout;
}

export function hostTriple() {
  return run('rustc', ['-vV']).match(/^host: (.+)$/m)[1].trim();
}

async function download({ url, sha256 }) {
  let lastError;
  for (let attempt = 1; attempt <= 4; attempt += 1) {
    try {
      const response = await fetch(url);
      if (!response.ok) throw new Error(`${url}: ${response.status} ${response.statusText}`);
      const bytes = Buffer.from(await response.arrayBuffer());
      const found = crypto.createHash('sha256').update(bytes).digest('hex');
      if (found !== sha256) throw new Error(`${url} has SHA-256 ${found}, expected ${sha256}`);
      return bytes;
    } catch (error) {
      lastError = error;
      await new Promise((resolve) => setTimeout(resolve, attempt * 2000));
    }
  }
  throw lastError;
}

async function fetchLibrary(library, tar = 'tar') {
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'runtime-'));
  try {
    fs.writeFileSync(path.join(work, 'archive'), await download(library));
    run(tar, ['-xf', 'archive', library.member], { cwd: work });
    fs.copyFileSync(path.join(work, library.member), path.join(runtimeDir, library.name));
    fs.chmodSync(path.join(runtimeDir, library.name), 0o755);
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

function copyVisualCpp() {
  const vswhere = path.join(process.env['ProgramFiles(x86)'], 'Microsoft Visual Studio', 'Installer', 'vswhere.exe');
  const found = run(vswhere, [
    '-latest', '-products', '*', '-find', 'VC\\Redist\\MSVC\\**\\x64\\Microsoft.VC*.CRT\\vcruntime140.dll',
  ])
    .split(/\r?\n/)
    .filter((file) => file && !file.includes('onecore'))
    .sort();
  if (found.length === 0) throw new Error('The Visual C++ runtime of Visual Studio was not found');
  const folder = path.dirname(found.at(-1));
  for (const name of VISUAL_CPP) fs.copyFileSync(path.join(folder, name), path.join(runtimeDir, name));
}

/** Fills src-tauri/runtime for a target and returns the names of the files. */
export async function prepareRuntime(target = hostTriple()) {
  fs.rmSync(runtimeDir, { recursive: true, force: true });
  fs.mkdirSync(runtimeDir, { recursive: true });
  if (ONNX_RUNTIME[target]) {
    await fetchLibrary(ONNX_RUNTIME[target]);
  } else if (target === 'x86_64-pc-windows-msvc') {
    // Windows' own tar: the one that Git brings can't read a zip file, which this is.
    await fetchLibrary(DIRECTML, path.join(process.env.SystemRoot, 'System32', 'tar.exe'));
    copyVisualCpp();
  } else if (target !== 'aarch64-apple-darwin') {
    throw new Error(`SubtitulosDaVinci has no installer for ${target}`);
  }
  return fs.readdirSync(runtimeDir).sort();
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const files = await prepareRuntime(process.argv[2]);
  console.log(files.length > 0 ? `src-tauri/runtime: ${files.join(', ')}` : 'nothing to prepare for this target');
}
