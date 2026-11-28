import { test, expect } from "@playwright/test";

test.use({ isMobile: true, hasTouch: true });

const fixture = `<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
  <link rel="stylesheet" href="/style.css"><main><canvas id="repo-city"></canvas></main>
  <script type="module">
    import { createTouchControls } from '/touch.mjs';
    const canvas = document.querySelector('canvas');
    document.documentElement.dataset.world = 'repo-reef';
    globalThis.touch = createTouchControls({ canvas, diving: () => true });
    document.documentElement.dataset.playing = '';
  </script>`;

async function openDive(page) {
  await page.route("**/reef-touch-fixture", route => route.fulfill({ contentType: "text/html", body: fixture }));
  await page.goto("/reef-touch-fixture");
  await expect(page.getByRole("navigation", { name: "Bathyscaphe controls" })).toBeVisible();
}

const sample = page => page.evaluate(() => JSON.parse(touch.take()));

for (const viewport of [{ width: 390, height: 844 }, { width: 844, height: 390 }, { width: 820, height: 1180 }]) {
  test(`Reef dive controls leave the scene clear at ${viewport.width}×${viewport.height}`, async ({ page }, info) => {
    await page.setViewportSize(viewport);
    // Given a dive with neither a wall nor the utility drawer open.
    await openDive(page);
    const controls = page.getByRole("navigation", { name: "Bathyscaphe controls" });
    const move = controls.getByRole("button", { name: "Move joystick" });
    const look = controls.getByRole("button", { name: "Look joystick" });
    const approach = controls.getByRole("button", { name: "Approach aimed file" });
    const menu = controls.getByRole("button", { name: "Dive tools" });
    await expect(controls.getByRole("button")).toHaveCount(8);
    for (const control of await controls.getByRole("button").all()) {
      const box = await control.boundingBox();
      expect(box.width).toBeGreaterThanOrEqual(44);
      expect(box.height).toBeGreaterThanOrEqual(44);
      expect(box.y).toBeGreaterThanOrEqual(viewport.height - 150);
    }
    expect((await move.boundingBox()).x).toBeLessThan(viewport.width / 3);
    expect((await look.boundingBox()).x).toBeGreaterThan(viewport.width * 2 / 3);
    await page.screenshot({ path: info.outputPath("dive.png") });

    // When the right thumb uses a scene action or opens the drawer, the same inputs reach the game.
    await approach.tap();
    expect((await sample(page)).pulses).toEqual(["KeyE"]);
    await controls.getByRole("button", { name: "Change map view" }).tap();
    expect((await sample(page)).pulses).toEqual(["KeyM"]);
    await menu.tap();
    await expect(menu).toHaveAttribute("aria-expanded", "true");
    await page.screenshot({ path: info.outputPath("tools.png") });
    await controls.getByRole("button", { name: "Drop or retrieve a survey buoy" }).tap();
    expect((await sample(page)).pulses).toEqual(["KeyO"]);
    await expect(menu).toHaveAttribute("aria-expanded", "false");

    // When the player taps away, closing the drawer cannot look or trigger an action.
    await menu.tap();
    await page.touchscreen.tap(viewport.width / 2, viewport.height / 2);
    await expect(menu).toHaveAttribute("aria-expanded", "false");
    expect(await sample(page)).toMatchObject({ look: [0, 0], pulses: [] });

    // Then a readable wall replaces dive actions with a held paint action.
    await page.locator("canvas").evaluate(canvas => canvas.setAttribute("data-touch-reading", ""));
    await expect(approach).toBeHidden();
    await expect(controls.getByRole("button", { name: "Ascend" })).toBeHidden();
    const spray = controls.getByRole("button", { name: "Apply selected paint" });
    await expect(spray).toBeVisible();
    const sprayBox = await spray.boundingBox();
    await page.mouse.move(sprayBox.x + 20, sprayBox.y + 20);
    await page.mouse.down();
    expect((await sample(page)).held).toContain("Fire");
    await page.mouse.up();
    expect((await sample(page)).held).toEqual([]);
    await expect(move).toBeVisible();
    await page.screenshot({ path: info.outputPath("reading.png") });
  });
}

test("one tap arms boost for two-thumb steering and releasing the move stick stops it", async ({ page, browserName, context }) => {
  test.skip(browserName !== "chromium", "Simultaneous touch input uses CDP");
  await page.setViewportSize({ width: 390, height: 844 });
  await openDive(page);
  const boost = page.getByRole("button", { name: "Boost thrusters" });
  await expect(boost).toHaveAttribute("aria-pressed", "false");
  await boost.tap();
  await expect(boost).toHaveAttribute("aria-pressed", "true");

  const move = await page.getByRole("button", { name: "Move joystick" }).boundingBox();
  const look = await page.getByRole("button", { name: "Look joystick" }).boundingBox();
  const center = (box, id) => ({ id, x: box.x + box.width / 2, y: box.y + box.height / 2 });
  const left = center(move, 1), right = center(look, 2);
  const cdp = await context.newCDPSession(page);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [left, right] });
  await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [
    { ...left, y: left.y - 34 }, { ...right, x: right.x + 24 },
  ] });
  const steering = await sample(page);
  expect(steering.move[1]).toBeGreaterThan(0.8);
  expect(steering.aim[0]).toBeGreaterThan(0);
  expect(steering.held).toContain("ShiftLeft");
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await cdp.detach();
  await expect(boost).toHaveAttribute("aria-pressed", "false");
  expect(await sample(page)).toMatchObject({ move: [0, 0], aim: [0, 0], held: [] });
});
