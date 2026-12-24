import { expect, test } from "./runner/suite.mjs";
import { Buffer } from "./runner/files.mjs";

test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, deviceScaleFactor: 2 });

test("opens a public Repo Reef dive on a phone without WebGPU", async ({ page }, info) => {
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  page.on("console", entry => {
    if (/Caught rendering error|panicked at|Shader.*error/i.test(entry.text())) errors.push(entry.text());
  });
  await page.addInitScript(() => Object.defineProperty(navigator, "gpu", { value: undefined }));
  const revision = "b".repeat(40);
  const source = "fn example() {}\n";
  await page.route("**/github/session", route => route.fulfill({ json: { enabled: false } }));
  await page.route("https://api.github.com/**", route => {
    const path = new URL(route.request().url()).pathname;
    return route.fulfill({ json: path.includes("/commits/") ? { sha: revision, parents: [] }
      : path.includes("/git/trees/") ? { tree: [{ path: "example.rs", type: "blob", mode: "100644", sha: revision, size: source.length }] }
      : path.includes("/git/blobs/") ? { encoding: "base64", content: Buffer.from(source).toString("base64"), size: source.length }
      : { default_branch: "main" } });
  });
  await page.goto("/?world=repo-reef&repo=owner%2Fmobile");
  await expect(page.locator("#start-screen")).toBeHidden({ timeout: 90_000 });
  const canvas = page.locator("#repo-city");
  await expect(canvas).toHaveAttribute("data-renderer", "webgl2");
  await expect(page.locator("#city-file")).toHaveText("example.rs");
  await expect.poll(async () => {
    const png = await canvas.screenshot();
    return page.evaluate(async encoded => {
      const bytes = Uint8Array.from(atob(encoded), char => char.charCodeAt(0));
      const image = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
      const surface = new OffscreenCanvas(image.width, image.height);
      const context = surface.getContext("2d");
      context.drawImage(image, 0, 0);
      image.close();
      const { data } = context.getImageData(surface.width / 4, surface.height / 3, surface.width / 2, surface.height / 4);
      const colors = new Set();
      for (let index = 0; index < data.length; index += 64) {
        colors.add([data[index], data[index + 1], data[index + 2]].join(","));
      }
      return colors.size;
    }, png.toString("base64"));
  }, { timeout: 30_000, message: `Repo Reef must draw a scene: ${errors.join("; ")}` }).toBeGreaterThan(12);
  expect(errors).toEqual([]);
  await page.screenshot({ path: info.outputPath("phone-reef.png") });
});
