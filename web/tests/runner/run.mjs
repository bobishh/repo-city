import { cases, config, defineFile, Skip } from "./suite.mjs";
import { Browser, connect } from "./page.mjs";

const report = (path, body) => fetch(`/__browser-tests/${path}`, { method: "POST", body });
async function log(message) {
  document.querySelector("pre").append(`${message}\n`);
  await report("log", message);
}

for (const spec of config.specs) {
  defineFile(spec);
  await import(`/tests/${spec}`);
}
const filter = new RegExp(config.grep);
const exclude = config.grepInvert ? new RegExp(config.grepInvert) : null;
const matches = (pattern, entry) => pattern && (pattern.test(entry.title) || pattern.test(entry.path));
const selected = cases.filter(entry => matches(filter, entry) && !matches(exclude, entry));
if (!selected.length) throw new Error(`No matching browser tests for ${config.grep}`);
if (config.list) {
  for (const { path, title } of selected) await log(`${path} › ${title}`);
  await report("result", JSON.stringify({ failed: 0 }));
} else {
  const transport = await connect(config.debugger);
  let passed = 0, failed = 0, skipped = 0;
  const groups = new Map();
  for (const entry of selected) {
    if (!groups.has(entry.path)) groups.set(entry.path, []);
    groups.get(entry.path).push(entry);
  }
  for (const entries of groups.values()) {
    for (const start of entries[0].before) await start();
    for (const entry of entries) {
      const label = `${entry.path} › ${entry.title}`;
      const outputPath = name => `${entry.path}/${entry.title.replace(/[^\w-]+/g, "-")}/${name}`;
      const info = { title: entry.title, outputPath };
      const browser = new Browser(transport, config.baseURL);
      const context = browser.context(entry.options);
      const page = context.defaultPage();
      const fixtures = { page, context, browser, baseURL: config.baseURL };
      let timer;
      try {
        await Promise.race([
          (async () => {
            for (const setup of entry.beforeEach) await setup(fixtures, info);
            await entry.run(fixtures, info);
            page.checkEvents();
          })(),
          new Promise((_, reject) => { timer = setTimeout(() => reject(new Error("Test timed out after 180 seconds")), 180_000); }),
        ]);
        passed++;
        await log(`PASS ${label}`);
      } catch (error) {
        if (error instanceof Skip) {
          skipped++;
          await log(`SKIP ${label} · ${error.message}`);
        } else {
          failed++;
          await log(`FAIL ${label}\n${error.stack ?? error}`);
          if (page.started) await page.screenshot({ path: outputPath("failure.png") }).catch(() => {});
        }
      } finally {
        clearTimeout(timer);
        await browser.close();
      }
    }
    for (const finish of entries[0].after) await finish();
  }
  await log(`${passed} passed, ${failed} failed, ${skipped} skipped`);
  await report("result", JSON.stringify({ failed }));
}
