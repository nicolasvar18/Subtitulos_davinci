// Compares every pin in models.json with Hugging Face. Run it after adding or
// changing a model: `node scripts/check-model-pins.mjs`. It uses the network and
// is not part of the tests or the app.
//
// Large files are compared with the SHA-256 in the repo's metadata. Small ones
// have none there, so they are downloaded and hashed.
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";

const HOST = "https://huggingface.co";
const manifest = JSON.parse(await readFile(new URL("../models.json", import.meta.url), "utf8"));

/** Every pinned file as { owner, repo, revision, path, size, sha256 }. */
function pinnedFiles() {
  const files = [];
  const add = (owner, source, list) => {
    for (const file of list) {
      files.push({ owner, repo: source.repo, revision: source.revision, ...file });
    }
  };
  for (const { id, source } of manifest.models) {
    if (source.type === "hf") add(id, source, source.files);
    if (source.type === "whisper-ggml") {
      const name = `ggml-${source.model}`;
      add(id, manifest.whisperGgml, [
        { path: `${name}.bin`, size: source.size, sha256: source.sha256 },
        { path: `${name}-encoder.mlmodelc.zip`, ...source.coreml },
      ]);
    }
  }
  for (const key of ["vad", "diarize", "diarizeSortformer", "aligner"]) {
    add(manifest[key].id, manifest[key], manifest[key].files);
  }
  return files;
}

async function get(url) {
  const response = await fetch(url, { headers: { "User-Agent": "model-metadata-check" } });
  if (!response.ok) throw new Error(`${response.status} for ${url}`);
  return response;
}

/** File metadata of a repo at a commit, by path. */
async function tree(repo, revision) {
  const files = new Map();
  let url = `${HOST}/api/models/${repo}/tree/${revision}?recursive=true`;
  while (url) {
    const response = await get(url);
    for (const file of await response.json()) files.set(file.path, file);
    url = response.headers.get("link")?.match(/<([^>]+)>; rel="next"/)?.[1];
  }
  return files;
}

const trees = new Map();
async function check(file) {
  const key = `${file.repo}@${file.revision}`;
  if (!trees.has(key)) trees.set(key, tree(file.repo, file.revision));
  const found = (await trees.get(key)).get(file.path);
  if (!found) return "not in the repo at this commit";
  if (found.size !== file.size) return `size is ${found.size}, not ${file.size}`;
  let sha256 = found.lfs?.oid;
  if (!sha256) {
    const response = await get(`${HOST}/${file.repo}/resolve/${file.revision}/${file.path}`);
    sha256 = createHash("sha256").update(Buffer.from(await response.arrayBuffer())).digest("hex");
  }
  return sha256 === file.sha256 ? null : `SHA-256 is ${sha256}, not ${file.sha256}`;
}

let failed = 0;
const files = pinnedFiles();
const results = await Promise.all(files.map((file) => check(file).catch((error) => String(error.message))));
results.forEach((problem, i) => {
  if (!problem) return;
  failed += 1;
  console.error(`${files[i].owner}: ${files[i].path}: ${problem}`);
});
console.log(`${files.length - failed} of ${files.length} pinned files match Hugging Face.`);
process.exitCode = failed ? 1 : 0;
