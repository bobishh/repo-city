import { all, common } from "@wooorm/starry-night";
import { copyFile, mkdir, readFile, writeFile } from "node:fs/promises";
import { gzipSync } from "node:zlib";

// Generate lazy imports and filename metadata from the pinned grammar packages.
// Grammar bodies are separate browser chunks, not part of the initial game load.
const generated = new URL("./.generated/", import.meta.url);
const upstream = JSON.parse(await readFile(new URL("./syntax-language-map.json", import.meta.url), "utf8"));
const scopes = new Set(all.map(grammar => grammar.scopeName));
const names = {}, extensions = {}, filenames = {}, interpreters = {};
// Common grammars win ambiguous extensions; the complete catalog stays loadable by name.
for (const grammar of [...all, ...common]) {
  for (const name of grammar.names) names[name.toLowerCase()] = grammar.scopeName;
  for (const extension of [...grammar.extensions, ...(grammar.extensionsWithDot ?? [])]) {
    extensions[extension.toLowerCase()] = grammar.scopeName;
  }
}
for (const language of upstream.languages) {
  if (!scopes.has(language.scope)) continue;
  for (const name of language.filenames) filenames[name.toLowerCase()] = language.scope;
  for (const name of language.interpreters) interpreters[name.toLowerCase()] = language.scope;
}
// Both Lean versions use .lean. Prefer current Lean 4; explicit Lean flags remain available.
if (scopes.has("source.lean4")) {
  extensions[".lean"] = "source.lean4";
  names.lean = "source.lean4";
  names.lean3 = "source.lean";
}
const catalog = { names, extensions, filenames, interpreters, count: scopes.size };
await mkdir(generated, { recursive: true });
await writeFile(new URL("syntax-catalog.mjs", generated),
  `export const catalog = ${JSON.stringify(catalog)};\n`);
await writeFile(new URL("syntax-loaders.mjs", generated), "export const loaders = {\n" +
  [...scopes].map(scope => `  ${JSON.stringify(scope)}: () => import(${JSON.stringify("@wooorm/starry-night/" + scope)}),`).join("\n") + "\n};\n");

if (process.argv.includes("--desktop")) {
  const entries = {};
  let offset = 0;
  const chunks = all.map(grammar => {
    const bytes = gzipSync(JSON.stringify(grammar), { level: 9 });
    entries[grammar.scopeName] = {
      offset,
      length: bytes.length,
      dependencies: grammar.dependencies ?? [],
    };
    offset += bytes.length;
    return bytes;
  });
  const config = new URL("../config/", import.meta.url);
  const upstreamFile = name => new URL(`./node_modules/@wooorm/starry-night/${name}`, import.meta.url);
  await Promise.all([
    writeFile(new URL("textmate-catalog.json", config), JSON.stringify({ ...catalog, entries }) + "\n"),
    writeFile(new URL("textmate-grammars.bin", config), Buffer.concat(chunks)),
    copyFile(upstreamFile("license"), new URL("../licenses/starry-night-MIT.txt", import.meta.url)),
    copyFile(upstreamFile("notice"), new URL("../licenses/starry-night-NOTICE.txt", import.meta.url)),
  ]);
}
