import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";

const [root, option] = process.argv.slice(2);
const glue = "repo_city.js";
const wasm = "repo_city_bg.wasm";
const packed = wasm + ".gz";
const shader = "webgpu-shader.mjs";
const engines = new Map([["game", [glue, shader]], ["game-gl", [glue]]]);

function pack(directory, files) {
  const path = join(directory, wasm);
  const bytes = readFileSync(path);
  const hash = createHash("sha256").update(readFileSync(join(directory, glue))).update(bytes);
  if (files.includes(shader)) hash.update(readFileSync(join(directory, shader)));
  const build = hash.digest("hex").slice(0, 24);
  const version = join(directory, build);
  mkdirSync(version, { recursive: true });
  for (const name of files) copyFileSync(join(directory, name), join(version, name));
  const link = join(directory, packed);
  rmSync(link, { force: true });
  writeFileSync(link, gzipSync(bytes, { level: 9 }), { flag: "wx" });
  renameSync(link, join(version, packed));
  symlinkSync(join(build, packed), link);
  unlinkSync(path);
  return build;
}

const index = join(root, "index.html");
const keep = new Set();
if (option === "--prune") {
  // Open tabs load their pinned engine on first use. Keep the outgoing pair too.
  try {
    const previous = readFileSync(index, "utf8");
    for (const [, id] of previous.matchAll(/data-engine(?:-gl)?-build="([0-9a-f]{24})"/g)) keep.add(id);
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
}
const [build, gl] = Array.from(engines, ([name, files]) => pack(join(root, name), files));
const html = readFileSync("web/index.html", "utf8")
  .replace('<html lang="en">', `<html lang="en" data-engine-build="${build}" data-engine-gl-build="${gl}">`)
  .replace('src="./app.mjs"', `src="./app.mjs?v=${build}-${gl}"`);
writeFileSync(index + ".new", html);
renameSync(index + ".new", index);

if (option === "--prune") {
  keep.add(build).add(gl);
  for (const [name, files] of engines) {
    const directory = join(root, name);
    const expected = new Set([...files, packed]);
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      if (!entry.isDirectory() || !/^[0-9a-f]{24}$/.test(entry.name) || keep.has(entry.name)) continue;
      const candidate = join(directory, entry.name);
      const contents = readdirSync(candidate, { withFileTypes: true });
      if (contents.length === expected.size && contents.every(file => file.isFile() && expected.has(file.name))) {
        rmSync(candidate, { recursive: true });
      }
    }
  }
}
