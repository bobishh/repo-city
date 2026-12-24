import { assert, test } from "./unit.mjs";
// The browser test server overlays generated assets on the source tree.
if (typeof window === "undefined") {
  const { registerHooks } = await import("node:module");
  const { readFile } = await import("node:fs/promises");
  const { pathToFileURL } = await import("node:url");
  const root = pathToFileURL((process.env.REPO_CITY_WEB_ROOT || "web/dist") + "/");
  registerHooks({
    resolve(specifier, context, next) {
      if (/^\.\/syntax(?:-chunks)?\//.test(specifier)) return next(new URL(specifier, root).href, context);
      return next(specifier, context);
    },
  });
  globalThis.fetch = async path => {
    if (String(path).endsWith("/syntax/onig.wasm")) {
      return new Response(await readFile(new URL("syntax/onig.wasm", root)), { headers: { "Content-Type": "application/wasm" } });
    }
    return new Response(await readFile(new URL(".." + path, import.meta.url)));
  };
}
const { catalog } = await import("./syntax/catalog.mjs");
const { loaders } = await import("./syntax/loaders.mjs");
const { tokenize } = await import("./syntax-worker.mjs");

test("the desktop pack matches the complete web grammar catalog", async () => {
  const { entries, ...desktop } = await (await fetch("/config/textmate-catalog.json")).json();
  const bytes = await (await fetch("/config/textmate-grammars.bin")).blob();
  assert.deepEqual(desktop, catalog);
  assert.equal(Object.keys(entries).length, catalog.count);
  for (const [name, { offset, length, dependencies }] of Object.entries(entries)) {
    const { default: grammar } = await import(loaders[name]);
    assert.deepEqual(dependencies, grammar.dependencies ?? []);
    const stream = bytes.slice(offset, offset + length).stream().pipeThrough(new DecompressionStream("gzip"));
    assert.deepEqual(await new Response(stream).json(), grammar);
  }
});

test("Lean and languages outside the old allowlist load real grammars with valid UTF-8 ranges", async () => {
  for (const [language, source] of [
    ["lean4", '/- λ 🪐 -/\r\nimport Mathlib\r\ntheorem city : 1 + 1 = 2 := by decide\r\n'],
    ["haskell", 'module City where\ncity = "λ"'],
    ["clojure", '(defn city [] "λ")'],
    ["lua", 'local city = "λ"\nreturn city'],
    ["nix", '{ city = "λ"; }'],
  ]) {
    const spans = await tokenize(language, source);
    assert.ok(spans.length > 0, `${language} should be highlighted`);
    const bytes = new TextEncoder().encode(source);
    for (let i = 0; i < spans.length; i += 3) {
      assert.ok(spans[i] < spans[i + 1] && spans[i + 1] <= bytes.length);
      new TextDecoder("utf-8", { fatal: true }).decode(bytes.subarray(spans[i], spans[i + 1]));
    }
  }
});

test("Rust colors real tokens across lines and measures ranges in UTF-8", async () => {
  const source = '/* 😀\nλ */\nfn main() { let s = "λ🛸"; let n = 12; }';
  const spans = await tokenize("rust", source);
  const bytes = new TextEncoder().encode(source);
  const tokens = [];
  for (let i = 0; i < spans.length; i += 3) {
    tokens.push([new TextDecoder().decode(bytes.subarray(spans[i], spans[i + 1])), spans[i + 2]]);
  }
  assert.ok(tokens.some(([text, kind]) => text.includes("λ */") && kind === 3));
  assert.ok(tokens.some(([text, kind]) => text === "fn" && kind === 1));
  assert.ok(tokens.some(([text, kind]) => text.includes("λ🛸") && kind === 2));
  assert.ok(tokens.some(([text, kind]) => text === "12" && kind === 4));
});

test("supported languages have token colors and JSON/TOML may be loaded independently", async () => {
  for (const [language, source] of [
    ["go", "package main\nfunc main() { println(42) }"],
    ["typescript", "const count: number = 3"],
    ["ruby", "puts 'robot'"],
    ["elixir", "defmodule City do\n  def demo, do: 123\nend"],
    ["elm", "port module City exposing (main)\nmain = 42"],
    ["toml", 'name = "city"'],
    ["json", '{"name":"city"}'],
  ]) assert.ok((await tokenize(language, source)).length > 0, language);
});

test("new source formats load their grammars on demand and preserve Unicode byte offsets", async () => {
  for (const [language, source, expected] of [
    ["python", 'def read():\n    return "привет 🦀"', "return"],
    ["bash", '#!/bin/bash\nif true; then echo "город"; fi', "if"],
    ["css", '.city { color: "cyan"; /* город */ }', "город"],
    ["html", '<section title="город">hello</section>', "section"],
    ["yaml", 'city: "город"\nfiles: 42', "город"],
    ["markdown", '# City\n\nRead `code` in the city.\n<!-- город -->', "City"],
  ]) {
    const spans = await tokenize(language, source);
    assert.ok(spans.length > 0, `${language} should load a real grammar`);
    const bytes = new TextEncoder().encode(source);
    const text = [];
    for (let i = 0; i < spans.length; i += 3) {
      assert.ok(spans[i] < spans[i + 1] && spans[i + 1] <= bytes.length, `${language}: valid byte range`);
      text.push(new TextDecoder("utf-8", { fatal: true }).decode(bytes.subarray(spans[i], spans[i + 1])));
    }
    assert.ok(text.some(token => token.includes(expected)), `${language}: expected token ${expected}`);
  }
  assert.deepEqual(await tokenize("unsupported-format", "readable source"), new Uint32Array());
});

test("file extensions request asynchronous syntax work including existing mjs aliases", async () => {
  const { createSyntaxCache } = await import("./syntax.mjs");
  const original = globalThis.Worker;
  const messages = [];
  globalThis.Worker = class {
    addEventListener() {}
    postMessage(message) { messages.push(message); }
  };
  try {
    for (const [path, language] of [
      ["src/main.PY", "source.python"], ["types.pyi", "source.python"], ["run.sh", "source.shell"],
      [".bashrc", "source.shell"], ["city.css", "source.css"], ["index.html", "text.html.basic"],
      ["config.yaml", "source.yaml"], ["config.yml", "source.yaml"], ["README.md", "text.md"],
      ["notes.markdown", "text.md"], ["syntax-worker.mjs", "source.js"],
      ["config.cjs", "source.js"], ["Mathlib/Basic.lean", "source.lean4"],
      ["Dockerfile", "source.dockerfile"], ["Makefile", "source.makefile"],
      ["build.hs", "source.haskell"], ["schema.sql", "source.sql"],
    ]) {
      const cache = createSyntaxCache();
      assert.equal(cache.spans(path, `source for ${path}`).length, 0, "source stays readable while pending");
      assert.equal(messages.at(-1)?.language, language, path);
    }
  } finally {
    globalThis.Worker = original;
  }
});
