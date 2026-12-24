export const config = await fetch("/__browser-tests/config").then(response => response.json());

export const cases = [];
let group;

export function defineFile(path) {
  group = { path, title: "", options: {}, before: [], after: [], beforeEach: [] };
}

export function test(title, run) {
  cases.push({ ...group, options: { ...group.options }, title: group.title + title, run });
}
test.use = options => Object.assign(group.options, options);
test.beforeAll = run => group.before.push(run);
test.afterAll = run => group.after.push(run);
test.beforeEach = run => group.beforeEach.push(run);
test.describe = (title, register) => {
  const parent = group;
  group = { ...parent, title: `${parent.title}${title} › `, options: { ...parent.options }, beforeEach: [...parent.beforeEach] };
  try { register(); } finally { group = parent; }
};

export class Skip extends Error {}
test.skip = (condition, reason) => { if (condition) throw new Skip(reason); };

export { expect } from "./expect.mjs";
