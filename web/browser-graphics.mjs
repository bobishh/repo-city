/*! @meta-uber/browser-graphics 0.1.0. Derived from Sarah in the Clouds web/boot.js. */

/** Probe a temporary canvas and release its graphics context before startup. */
export function supportsWebGL(renderer, createCanvas = () => document.createElement("canvas")) {
  try {
    const canvas = createCanvas();
    const context = renderer === "webgl2"
      ? canvas.getContext("webgl2")
      : canvas.getContext("webgl") || canvas.getContext("experimental-webgl");
    context?.getExtension("WEBGL_lose_context")?.loseContext();
    return Boolean(context);
  } catch {
    return false;
  }
}

/** Choose a supported renderer from the builds shipped by this game. */
export async function selectRenderer({
  available,
  requested,
  browser = navigator,
  createCanvas,
}) {
  if (requested === "webgl2" && available.includes("webgl2")) {
    if (supportsWebGL("webgl2", createCanvas)) return { id: "webgl2", software: false };
    throw new Error("WebGL 2 is unavailable in this browser.");
  }

  const appleWebKit = browser.vendor === "Apple Computer, Inc."
    && /AppleWebKit\//.test(browser.userAgent);
  const order = appleWebKit ? ["webgl2", "webgpu", "webgl"] : ["webgpu", "webgl2", "webgl"];

  for (const id of order) {
    if (!available.includes(id)) continue;
    if (id !== "webgpu") {
      if (supportsWebGL(id, createCanvas)) return { id, software: false };
      continue;
    }
    try {
      const adapter = await browser.gpu?.requestAdapter();
      if (adapter) return { id, software: Boolean(adapter.info?.isFallbackAdapter) };
    } catch {
      // Adapter creation can reject even when navigator.gpu is present.
    }
  }

  if (available.length === 1 && available.includes("webgpu")) {
    throw new Error("WebGPU is unavailable. Enable hardware graphics or use a supported browser.");
  }
  throw new Error("This game needs a browser with WebGPU or WebGL 2.");
}
