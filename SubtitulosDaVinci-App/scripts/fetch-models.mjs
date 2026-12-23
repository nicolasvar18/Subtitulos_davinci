#!/usr/bin/env node

// Downloads models into a folder that the app can import on a computer without
// internet (Models > Import from a folder, or `subtitulos-davinci --import-models <folder>`):
//
//   node scripts/fetch-models.mjs <folder> [model ...]
//
// Without names it gets what the automatic model needs: Parakeet, Whisper base and the
// voice detection. Which files, and their SHA-256, is in models.json.

import crypto from 'crypto';
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';

const { models, vad, whisperGgml } = JSON.parse(
  fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'models.json'), 'utf8'),
);

/** The files of a model as { url, name, size, sha256 }. */
function filesOf(id) {
  const model = id === vad.id ? { id, source: vad } : models.find((entry) => entry.id === id);
  if (!model) throw new Error(`There is no model ${id}. Known: ${models.map((entry) => entry.id).join(', ')}`);
  const { source } = model;
  if (source.type === 'composite') return source.models.flatMap(filesOf);
  if (source.type === 'whisper-ggml') {
    const name = `ggml-${source.model}.bin`;
    return [{ url: huggingFace(whisperGgml.repo, whisperGgml.revision, name), name, size: source.size, sha256: source.sha256 }];
  }
  return source.files.map((file) => ({
    url: huggingFace(file.repo ?? source.repo, file.revision ?? source.revision, file.path),
    name: path.join(id, ...(file.dest ?? file.path).split('/')),
    size: file.size,
    sha256: file.sha256,
  }));
}

function huggingFace(repo, revision, file) {
  return `https://huggingface.co/${repo}/resolve/${revision}/${file}`;
}

async function hashOf(file) {
  const hash = crypto.createHash('sha256');
  for await (const chunk of fs.createReadStream(file)) hash.update(chunk);
  return hash.digest('hex');
}

async function download({ url, name, size, sha256 }, folder) {
  const target = path.join(folder, name);
  if (fs.existsSync(target) && fs.statSync(target).size === size && (await hashOf(target)) === sha256) {
    console.log(`${name}: already there`);
    return;
  }
  fs.mkdirSync(path.dirname(target), { recursive: true });
  const partial = `${target}.part`;
  for (let attempt = 1; ; attempt += 1) {
    try {
      const response = await fetch(url);
      if (!response.ok) throw new Error(`${response.status} ${response.statusText}`);
      const file = fs.createWriteStream(partial);
      for await (const chunk of response.body) {
        if (!file.write(chunk)) await new Promise((resolve) => file.once('drain', resolve));
      }
      await new Promise((resolve, reject) => file.end((error) => (error ? reject(error) : resolve())));
      const found = await hashOf(partial);
      if (found !== sha256) throw new Error(`its SHA-256 is ${found}, expected ${sha256}`);
      fs.renameSync(partial, target);
      console.log(`${name}: ${(size / 1e6).toFixed(1)} MB`);
      return;
    } catch (error) {
      fs.rmSync(partial, { force: true });
      if (attempt === 4) throw new Error(`${url}: ${error.message}`);
      await new Promise((resolve) => setTimeout(resolve, attempt * 3000));
    }
  }
}

const [folder, ...ids] = process.argv.slice(2);
if (!folder) {
  console.error('Usage: node scripts/fetch-models.mjs <folder> [model ...]');
  process.exit(2);
}
const wanted = [vad.id, ...(ids.length > 0 ? ids : ['auto'])].flatMap(filesOf);
for (const file of new Map(wanted.map((entry) => [entry.name, entry])).values()) {
  await download(file, folder);
}
