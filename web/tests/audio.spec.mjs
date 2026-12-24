import { test, expect } from "./runner/suite.mjs";

const audioFixture = new URL("./fixtures/audio.html", import.meta.url).href;

async function fixture(page, unsupported = false) {
  await page.goto(audioFixture + (unsupported ? "?unsupported=1" : ""));
  await page.waitForFunction(() => Boolean(window.audio));
  expect(await page.evaluate(() => audio.settings().ambience)).toBe(false);
  await page.evaluate(() => audio.updateSettings({ ambience: true }));
}

test("trusted city gesture starts real worklet audio; mute, off and repository picker silence it", async ({ page }) => {
  await fixture(page);
  expect(await page.evaluate(() => audio.available().state)).toBe("locked");
  await page.evaluate(() => { window.pickerOpen = true; });
  await page.getByRole("button", { name: "Start city" }).click();
  await expect.poll(() => page.evaluate(() => audio.available().state)).toBe("suspended");
  // Repository loading may finish after the trusted click; it must not require another click.
  await page.evaluate(() => { window.pickerOpen = false; audio.refresh(); });
  await expect.poll(() => page.evaluate(() => audio.available())).toMatchObject({ state: "running", error: "" });
  await expect.poll(() => page.evaluate(() => { const state = audio.available(); if (state.error) throw new Error(state.error); return signal(); })).toBeGreaterThan(0.0001);
  await page.evaluate(() => audio.updateSettings({ volume: 0 }));
  await expect.poll(() => page.evaluate(() => signal())).toBeLessThan(0.00001);
  await page.reload();
  await page.waitForFunction(() => Boolean(window.audio));
  expect(await page.evaluate(() => audio.settings().volume)).toBe(0);
  await page.evaluate(() => audio.updateSettings({ volume: 0.18 }));
  await page.getByRole("button", { name: "Start city" }).click();
  await expect.poll(() => page.evaluate(() => signal())).toBeGreaterThan(0.0001);
  await page.getByRole("button", { name: "Open repository picker" }).click();
  await expect.poll(() => page.evaluate(() => signal())).toBeLessThan(0.00001);
  await page.getByRole("button", { name: "Open repository picker" }).click();
  await expect.poll(() => page.evaluate(() => signal())).toBeGreaterThan(0.0001);
  await page.evaluate(() => audio.updateSettings({ ambience: false }));
  await expect.poll(() => page.evaluate(() => signal())).toBeLessThan(0.00001);
});

test("unsupported WebAudio leaves the city interactive", async ({ page }) => {
  await fixture(page, true);
  await page.getByRole("button", { name: "Start city" }).click();
  expect(await page.evaluate(() => audio.available().state)).toBe("unsupported");
  await page.getByRole("button", { name: "Open repository picker" }).click();
  expect(await page.evaluate(() => window.pickerOpen)).toBe(true);
});

test("radio synthesizes a real signal with ambience off and mutes cleanly", async ({ page }) => {
  await page.goto(audioFixture);
  await page.waitForFunction(() => Boolean(window.audio));
  expect(await page.evaluate(() => audio.settings().radio)).toBe("off");
  await page.evaluate(() => audio.updateSettings({ radio: "space_trance" }));
  expect(await page.evaluate(() => audio.available().state)).toBe("locked");
  await page.getByRole("button", { name: "Start city" }).click();
  await expect.poll(() => page.evaluate(() => audio.available())).toMatchObject({ state: "running", error: "" });
  await expect.poll(() => page.evaluate(() => signal())).toBeGreaterThan(0.001);
  expect(await page.evaluate(() => audio.settings().ambience)).toBe(false);
  await page.evaluate(() => audio.updateSettings({ radio: "techno" }));
  await expect.poll(() => page.evaluate(() => signal())).toBeGreaterThan(0.001);
  await page.evaluate(() => audio.updateSettings({ radio: "off" }));
  await expect.poll(() => page.evaluate(() => signal())).toBeLessThan(0.00001);
});

test("visibility changes silence the real audio graph and resume it after returning", async ({ page }) => {
  await fixture(page);
  await page.getByRole("button", { name: "Start city" }).click();
  await expect.poll(() => page.evaluate(() => signal())).toBeGreaterThan(0.0001);
  // Headless Chromium keeps every tab visible; drive the same browser visibility event explicitly.
  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value: "hidden" });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect.poll(() => page.evaluate(() => signal())).toBeLessThan(0.00001);
  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value: "visible" });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect.poll(() => page.evaluate(() => signal())).toBeGreaterThan(0.0001);
});
