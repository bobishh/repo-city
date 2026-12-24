export const sleep = milliseconds => new Promise(resolve => setTimeout(resolve, milliseconds));

export async function retry(callback, { timeout = 5000, message = "Condition did not become true" } = {}) {
  const deadline = performance.now() + timeout;
  let error;
  do {
    try {
      const value = await callback();
      if (value) return value;
      error = undefined;
    } catch (failure) { error = failure; }
    await sleep(65);
  } while (performance.now() < deadline);
  throw error ?? new Error(message);
}

const pattern = Symbol("pattern");
const whitespace = value => String(value ?? "").replace(/\s+/g, " ").trim();
const close = (actual, expected, digits = 2) => Math.abs(actual - expected) < 0.5 * 10 ** -digits;
const matches = (actual, expected) => expected instanceof RegExp
  ? (expected.lastIndex = 0, expected.test(String(actual))) : actual === expected;
const contains = (actual, expected) => expected instanceof RegExp
  ? matches(actual, expected) : typeof actual === "string" && actual.includes(expected);

function equal(actual, expected, subset = false) {
  if (expected?.[pattern]) return expected[pattern](actual);
  if (Object.is(actual, expected)) return true;
  if (actual === null || expected === null || typeof actual !== "object" || typeof expected !== "object") return false;
  if (Array.isArray(actual) !== Array.isArray(expected)) return false;
  if (!subset && Object.keys(actual).length !== Object.keys(expected).length) return false;
  return Object.keys(expected).every(key => Object.hasOwn(actual, key) && equal(actual[key], expected[key], subset));
}

const scalar = {
  toBe: Object.is,
  toEqual: equal,
  toMatch: matches,
  toMatchObject: (actual, expected) => equal(actual, expected, true),
  toContain: (actual, expected) => actual?.includes(expected),
  toHaveLength: (actual, expected) => actual?.length === expected,
  toBeCloseTo: close,
  toBeEmpty: actual => actual?.length === 0,
  toBeGreaterThan: (actual, expected) => actual > expected,
  toBeGreaterThanOrEqual: (actual, expected) => actual >= expected,
  toBeLessThan: (actual, expected) => actual < expected,
  toBeLessThanOrEqual: (actual, expected) => actual <= expected,
  toBeNull: actual => actual === null,
  toBeTruthy: Boolean,
};

const locator = {
  toBeAttached: state => state.count > 0,
  toBeHidden: state => !state.visible,
  toBeVisible: state => state.visible,
  toBeChecked: state => state.checked,
  toBeDisabled: state => state.disabled,
  toBeEnabled: state => state.count > 0 && !state.disabled,
  toBeFocused: state => state.focused,
  toBeEmpty: state => state.count > 0 && !whitespace(state.value ?? state.text),
  toHaveCount: (state, expected) => state.count === expected,
  toHaveAttribute: (state, name, expected) => Object.hasOwn(state.attributes, name) && (expected === undefined || matches(state.attributes[name], expected)),
  toHaveText: (state, expected) => Array.isArray(expected) ? equal(state.texts.map(whitespace), expected.map(whitespace)) : matches(whitespace(state.text), expected instanceof RegExp ? expected : whitespace(expected)),
  toContainText: (state, expected) => contains(whitespace(state.text), expected instanceof RegExp ? expected : whitespace(expected)),
  toHaveValue: (state, expected) => matches(state.value, expected),
  toHaveAccessibleName: (state, expected) => matches(state.name, expected),
  toHaveAccessibleDescription: (state, expected) => matches(state.description, expected),
  toHaveCSS: (state, _name, expected) => matches(state.css, expected),
  toHaveJSProperty: (state, _name, expected) => equal(state.property, expected),
};

function detail(value) {
  try {
    const encoded = JSON.stringify(value);
    return encoded ? encoded.slice(0, 1600) : String(value);
  } catch { return String(value); }
}

function assertions(input, poll, options = {}, negated = false) {
  return new Proxy({}, {
    get(_, key) {
      if (key === "not") return assertions(input, poll, options, !negated);
      return (...args) => {
        const check = (predicate, actual, expected) => {
          if (Boolean(predicate(actual, ...expected)) === negated) {
            throw new Error(`${options.message ? `${options.message}: ` : ""}Expected ${detail(actual)} ${negated ? "not " : ""}${key} ${expected.map(detail).join(", ")}`);
          }
          return true;
        };
        if (input?.locatorState) {
          const predicate = locator[key];
          if (!predicate) throw new Error(`Unknown locator assertion ${String(key)}`);
          const opts = args.at(-1)?.timeout !== undefined ? args.pop() : options;
          return retry(async () => check(predicate, await input.locatorState(key, args[0]), args), opts);
        }
        if (input?.pageState && ["toHaveURL", "toHaveTitle"].includes(key)) {
          return retry(async () => check(matches, await input.pageState(key), args), args[1]);
        }
        const predicate = scalar[key];
        if (!predicate) throw new Error(`Unknown assertion ${String(key)}`);
        return poll ? retry(async () => check(predicate, await input(), args), options) : check(predicate, input, args);
      };
    },
  });
}

export function expect(input) { return assertions(input, false); }
expect.poll = (read, options) => assertions(read, true, options);
expect.objectContaining = expected => ({ [pattern]: actual => equal(actual, expected, true) });
expect.stringContaining = expected => ({ [pattern]: actual => contains(actual, expected) });
expect.stringMatching = expected => ({ [pattern]: actual => matches(actual, expected) });
expect.closeTo = (expected, digits) => ({ [pattern]: actual => close(actual, expected, digits) });
