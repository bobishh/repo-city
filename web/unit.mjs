import { expect } from "./tests/runner/expect.mjs";

const { test: scenario } = typeof window === "undefined"
  ? await import("node:test")
  : await import("./tests/runner/suite.mjs");

export function test(title, run) {
  scenario("unit: " + title, run);
}

function fail(message) {
  throw new Error(message ?? "Unexpected call");
}

export const assert = {
  fail,
  ok(value, message) { if (!value) fail(message ?? "Expected truthy value"); },
  equal(value, expected, message) {
    if (!Object.is(value, expected)) fail(message ?? ("Expected " + expected + ", received " + value));
  },
  notEqual(value, expected) { expect(value).not.toBe(expected); },
  deepEqual(value, expected) { expect(value).toEqual(expected); },
  notDeepEqual(value, expected) { expect(value).not.toEqual(expected); },
  match(value, pattern) { expect(value).toMatch(pattern); },
  doesNotMatch(value, pattern) { expect(value).not.toMatch(pattern); },
  throws(run) {
    try { run(); } catch { return; }
    fail("Expected exception");
  },
  async rejects(promise, expected) {
    try { await promise; }
    catch (error) {
      if (expected instanceof RegExp) expect(String(error)).toMatch(expected);
      else if (expected && !(error instanceof expected)) throw error;
      return;
    }
    fail("Expected rejected promise");
  },
};
