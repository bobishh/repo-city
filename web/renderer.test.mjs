import assert from "node:assert/strict";
import { test } from "node:test";
import { selectRenderer as select } from "./browser-graphics.mjs";

const selectRenderer = (query, browser, webgl) => select({
  available: ["webgpu", "webgl2"],
  requested: query.get("renderer"),
  browser,
  createCanvas: () => ({ getContext: () => webgl() ? { getExtension: () => null } : null }),
});

const desktop = { vendor: "Google Inc.", userAgent: "Chrome" };
const safari = { vendor: "Apple Computer, Inc.", userAgent: "AppleWebKit/605.1.15" };
const automatic = new URLSearchParams();

test("Safari uses WebGL 2 even when it advertises WebGPU", async () => {
  const browser = { ...safari, gpu: { requestAdapter() { assert.fail("WebGPU probe on Safari"); } } };
  assert.equal((await selectRenderer(automatic, browser, () => true)).id, "webgl2");
});

test("a working WebGPU adapter is used on other browsers", async () => {
  const browser = { ...desktop, gpu: { requestAdapter: async () => ({ info: { isFallbackAdapter: true } }) } };
  assert.deepEqual(await selectRenderer(automatic, browser, () => assert.fail("WebGL probe")),
    { id: "webgpu", software: true });
});

test("WebGPU refusal falls back and a browser with neither backend reports an error", async () => {
  const browser = { ...desktop, gpu: { requestAdapter: async () => { throw Error("unavailable"); } } };
  assert.equal((await selectRenderer(automatic, browser, () => true)).id, "webgl2");
  await assert.rejects(selectRenderer(automatic, browser, () => false), /WebGPU or WebGL 2/);
});

test("the WebGL 2 retry never reuses a WebGPU adapter", async () => {
  const browser = { ...desktop, gpu: { requestAdapter() { assert.fail("WebGPU retry"); } } };
  const retry = new URLSearchParams("renderer=webgl2");
  assert.equal((await selectRenderer(retry, browser, () => true)).id, "webgl2");
  await assert.rejects(selectRenderer(retry, browser, () => false), /WebGL 2 is unavailable/);
});
