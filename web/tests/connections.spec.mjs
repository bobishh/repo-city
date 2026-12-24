import { expect, test } from "./runner/suite.mjs";
import { Buffer } from "./runner/files.mjs";
import { expectClosed, expectOpen, gpuClick, gpuFill, servicePanel } from "./gpu-tablet.mjs";

test("saves a parsed import, opens its canvas, and follows it with VibePad closed", async ({ page }) => {
  const revision = "a".repeat(40);
  const base = "b".repeat(40);
  const files = [
    { path: "src/entry.ts", sha: "1".repeat(40), source: 'import { answer } from "./target";\nconsole.log(answer);\n' },
    { path: "src/target.ts", sha: "2".repeat(40), source: "\n\nexport const answer = 42;\n" },
  ];
  await page.addInitScript(() => {
    localStorage.setItem("repo-city-guide-v1", "seen");
    document.addEventListener("DOMContentLoaded", () => {
      document.documentElement.setAttribute("data-canvas-inspection", "");
    }, { once: true });
  });
  await page.route("**/github/session", route => route.fulfill({ json: { enabled: false } }));
  await page.route("https://api.github.com/**", route => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/repos/owner/connections") return route.fulfill({ json: { default_branch: "main" } });
    if (path.includes("/commits/")) return route.fulfill({ json: { sha: revision, parents: [{ sha: base }] } });
    if (path.includes("/git/trees/")) return route.fulfill({ json: {
      tree: files.map(({ path, sha, source }) => ({ path, sha, size: source.length, mode: "100644", type: "blob" })),
    } });
    const file = files.find(file => path.endsWith(file.sha));
    if (!file) return route.fulfill({ status: 404, json: {} });
    return route.fulfill({ json: {
      size: file.source.length, encoding: "base64", content: Buffer.from(file.source).toString("base64"),
    } });
  });

  await page.goto("/?repo=owner%2Fconnections");
  await expect(page.locator("#start-screen")).toBeHidden({ timeout: 90_000 });
  const canvas = page.locator("#repo-city");
  const panel = servicePanel(page);
  const press = key => page.keyboard.press(key, { delay: 140 });
  const control = name => panel.getByRole("button", { name, exact: true, includeHidden: true });

  await canvas.focus();
  await press("ControlOrMeta+p");
  await expectOpen(page, "Find a file");
  await gpuFill(page, panel.getByRole("searchbox", { includeHidden: true }), "entry.ts");
  await press("Enter");
  await expectClosed(page);
  await expect(page.locator("#city-file")).toHaveText("entry.ts");

  await press("Tab");
  await expectOpen(page, "Changed files");
  await press("Alt+2");
  await expectOpen(page, "Connections");
  await expect(control("src/entry.ts:1 → src/target.ts:3")).toBeAttached();
  await gpuClick(page, control("Save connection"));
  await expect(control("Remove")).toBeAttached();

  await gpuClick(page, control("Canvas"));
  await expect(canvas).toHaveAttribute("data-diff-canvas", /src\/entry.ts/);
  await expect(canvas).toHaveAttribute("data-diff-canvas", /src\/target.ts/);
  await press("Escape");
  await expect(canvas).not.toHaveAttribute("data-diff-canvas");
  await expectOpen(page, "Connections");
  await expect(control("Connections canvas")).toBeAttached();
  await gpuClick(page, control("City"));
  await expectClosed(page);
  await press("Period");
  await expect(page.locator("#city-file")).toHaveText("target.ts");

  await press("Tab");
  await expectOpen(page, "Connections");
  await gpuClick(page, control("Remove"));
  await expect(control("Remove")).toHaveCount(0);
});
