class AssertionError extends Error {}

function assert(value, message = "Assertion failed") {
  if (!value) throw new AssertionError(message);
}

function canonical(value) {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === "object") {
    return Object.fromEntries(Object.keys(value).sort().map(key => [key, canonical(value[key])]));
  }
  return value;
}

assert.AssertionError = AssertionError;
assert.equal = (actual, expected, message) => assert(Object.is(actual, expected), message ?? `Expected ${expected}, got ${actual}`);
assert.deepEqual = (actual, expected) => assert.equal(JSON.stringify(canonical(actual)), JSON.stringify(canonical(expected)));
assert.rejects = async (run, pattern) => {
  try {
    await (typeof run === "function" ? run() : run);
  } catch (error) {
    assert(pattern.test(String(error)), `Expected ${pattern}, got ${error}`);
    return;
  }
  assert(false, `Expected rejection matching ${pattern}`);
};

export { assert };
export const sleep = (ms) => new Promise(resolve => setTimeout(resolve, ms));
export const randomBytes = (length) => crypto.getRandomValues(new Uint8Array(length));
export const utf8 = (text) => new TextEncoder().encode(text);
export const decode = (bytes) => new TextDecoder().decode(bytes);

export function concat(...parts) {
  const bytes = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    bytes.set(part, offset);
    offset += part.length;
  }
  return bytes;
}
