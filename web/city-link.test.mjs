import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { repositoryInput, cityURL, shareURL } from "./city-link.mjs";

const origin = "https://repo-city.example";
const url = path => new URL(path, origin);

test("a GitHub host swap opens a repository or pull request, with legacy links still accepted", () => {
  assert.equal(repositoryInput(url("/rails/solid_queue")), "rails/solid_queue");
  assert.equal(repositoryInput(url("/github/docs/")), "github/docs");
  assert.equal(repositoryInput(url("/owner/project.js/pull/123/?renderer=webgl2")), "https://github.com/owner/project.js/pull/123");
  assert.equal(repositoryInput(url("/?repo=sqlite%2Fsqlite")), "sqlite/sqlite");
  assert.equal(repositoryInput(url("/?pr=https://github.com/a/b/pull/2")), "https://github.com/a/b/pull/2");
  for (const path of ["/", "/assets/og.jpg", "/github/session", "/a/b/pull/0", "/a/b/tree/main", "/a/b/pull/12x"]) {
    assert.equal(repositoryInput(url(path)), "", path);
  }
});

test("sharing keeps the comparison and exact file, excluding browser settings and room credentials", () => {
  const repo = cityURL(origin, "https://github.com/facebook/react.git", {});
  assert.equal(shareURL(repo).href, origin + "/facebook/react");
  const pull = cityURL(origin, "https://github.com/a/b/pull/123/files#diff-old", { ref: "stale" });
  assert.equal(shareURL(pull).href, origin + "/a/b/pull/123");
  const view = cityURL(origin, "a/b", { ref: "topic/one", base: "main", exact: true, world: "repo-polis" });
  assert.equal(view.href, origin + "/a/b?ref=topic%2Fone&base=main&exact=1&world=repo-polis");
  const file = "src/a + #λ.rs";
  const shared = shareURL(url(view.href + "&renderer=webgl2&world-picker=1&github=connected&file=old#room=secret"), file);
  assert.equal(shared.href, view.href + "&file=src%2Fa+%2B+%23%CE%BB.rs");
  assert.equal(shared.searchParams.get("file"), file);
  assert.equal(shareURL(shared).href, view.href);
});

test("each featured button selects its default branch and submits the picker once", async () => {
  const html = await readFile(new URL("./index.html", import.meta.url), "utf8");
  const names = [...html.matchAll(/<button type="button" data-repository="([^"]+)"/g)].map(m => m[1]);
  assert.deepEqual(names, ["rails/solid_queue", "bevyengine/bevy", "sqlite/sqlite", "facebook/react"]);
  const presets = names.map(repository => Object.assign(new EventTarget(), { dataset: { repository } }));
  const field = () => Object.assign(new EventTarget(), {
    hasAttribute: () => false, labels: [{}], setAttribute() {}, removeAttribute() {}, append() {}, value: "old",
  });
  const elements = { repo: field(), ref: field(), base: field() };
  const opens = [];
  const form = Object.assign(field(), { elements, querySelectorAll: () => presets,
    requestSubmit() { opens.push(Object.values(elements).map(input => input.value)); } });
  const selection = field();
  const previousFetch = globalThis.fetch;
  globalThis.document = {
    querySelector: selector => selector === "#repository-form" ? form : selector === "#selected-repository" ? selection : field(),
    createElement: field,
  };
  globalThis.fetch = async () => Response.json(null);
  try {
    await import("./github-picker.mjs");
    for (const button of presets) {
      button.dispatchEvent(new Event("click"));
      assert.equal(selection.textContent, button.dataset.repository);
    }
    assert.deepEqual(opens, names.map(name => [name, "", ""]));
  } finally {
    globalThis.fetch = previousFetch;
    delete globalThis.document;
  }
});

test("the Worker serves the shell for swapped URLs and keeps asset paths intact", async () => {
  const { default: worker } = await import("./worker.mjs");
  const env = { ASSETS: { fetch: request => new URL(request.url).pathname } };
  for (const path of ["/owner/repo", "/github/docs", "/owner/repo/pull/123?file=main.js"]) {
    assert.equal(await worker.fetch(new Request(url(path)), env), "/");
  }
  for (const path of ["/robots.txt", "/sitemap.xml", "/assets/og.jpg", "/game/app.js", "/game-gl/app.js", "/mesh/host.js", "/licenses/LICENSE-MIT"]) {
    assert.equal(await worker.fetch(new Request(url(path)), env), path);
  }
});
