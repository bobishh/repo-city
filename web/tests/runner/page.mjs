import { retry, sleep } from "./expect.mjs";
import { Bytes, fromBase64, toBase64, writeFile } from "./files.mjs";
import { Input } from "./input.mjs";
import { Locator } from "./locator.mjs";

export async function connect(url) {
  const socket = new WebSocket(url);
  await new Promise((resolve, reject) => {
    socket.addEventListener("open", resolve, { once: true });
    socket.addEventListener("error", () => reject(new Error("Could not connect to isolated Chromium DevTools")), { once: true });
  });
  let nextId = 0;
  const pending = new Map(), sessions = new Map();
  socket.addEventListener("message", event => {
    const message = JSON.parse(event.data);
    if (message.id !== undefined) {
      const request = pending.get(message.id);
      if (request) {
        pending.delete(message.id);
        clearTimeout(request.timer);
        if (message.error) request.reject(new Error(`${request.method}: ${message.error.message} ${message.error.data ?? ""}`));
        else request.resolve(message.result);
      }
    } else sessions.get(message.sessionId)?.(message.method, message.params);
  });
  socket.addEventListener("close", () => {
    for (const { timer, reject } of pending.values()) {
      clearTimeout(timer);
      reject(new Error("Chromium disconnected"));
    }
    pending.clear();
  });
  return {
    sessions,
    send(method, params = {}, sessionId, timeout = 45_000) {
      return new Promise((resolve, reject) => {
        const id = ++nextId;
        const timer = setTimeout(() => {
          pending.delete(id);
          reject(new Error(`Chromium timed out on ${method}`));
        }, timeout);
        pending.set(id, { method, resolve, reject, timer });
        socket.send(JSON.stringify({ id, method, params, sessionId }));
      });
    },
  };
}

export class Browser {
  constructor(transport, baseURL) {
    this.transport = transport;
    this.baseURL = baseURL;
    this.contexts = new Set();
  }
  context(options) {
    const context = new Context(this, options);
    this.contexts.add(context);
    return context;
  }
  async newContext(options) { return this.context(options); }
  async close() { await Promise.all([...this.contexts].map(context => context.close())); }
}

class Context {
  constructor(browser, options) {
    this.browser = browser;
    this.options = options ?? {};
    this.pages = new Set();
  }
  id() {
    return this.creating ??= this.browser.transport.send("Target.createBrowserContext", { disposeOnDetach: true })
      .then(result => result.browserContextId);
  }
  defaultPage() {
    const page = new Page(this);
    this.pages.add(page);
    return page;
  }
  async newPage() {
    const page = this.defaultPage();
    await page.ready();
    return page;
  }
  async newCDPSession(page) { return { send: page.send.bind(page), async detach() {} }; }
  async close() {
    this.browser.contexts.delete(this);
    if (!this.creating) return;
    try {
      await this.browser.transport.send("Target.disposeBrowserContext", { browserContextId: await this.id() });
    } finally {
      for (const page of this.pages) page.detach();
      this.pages.clear();
    }
  }
}

function requestInfo(request) {
  return {
    url: () => request.url,
    method: () => request.method,
    headers: () => request.headers,
    postDataJSON: () => JSON.parse(request.postData ?? "null"),
  };
}

function decodeValue(result) {
  const { type, value } = result ?? {};
  switch (type) {
    case "undefined": return undefined;
    case "null": return null;
    case "number": return Number(value);
    case "array": return value?.map(decodeValue);
    case "object": return value ? Object.fromEntries(value.map(([name, item]) => [name, decodeValue(item)])) : undefined;
    default: return value;
  }
}

function glob(pattern) {
  return new RegExp("^" + pattern.split(/(\*\*|\*)/).map(part => ({ "**": ".*", "*": "[^/]*" })[part]
    ?? part.replace(/[.+?^${}()|[\]\\]/g, "\\$&")).join("") + "$");
}

class Page {
  constructor(context) {
    this.owner = context;
    this.transport = context.browser.transport;
    this.baseURL = context.browser.baseURL;
    this.viewport = context.options.viewport ?? { width: 1280, height: 800 };
    this.location = "about:blank";
    this.handlers = new Map();
    this.routes = [];
    this.workers = new Set();
    this.blockedURLs = [];
    this.loaderStates = new Set();
    this.errors = [];
    const input = new Input(this);
    ({ keyboard: this.keyboard, mouse: this.mouse, touchscreen: this.touchscreen } = input);
    this.clock = {
      install: () => this.#installClock(),
      fastForward: milliseconds => this.evaluate(time => window.__testFastForward(time), milliseconds),
    };
  }
  context() { return this.owner; }
  detach() {
    this.transport.sessions.delete(this.sessionId);
    for (const sessionId of this.workers) this.transport.sessions.delete(sessionId);
    this.workers.clear();
  }
  async close() {
    if (!this.started) return;
    await this.ready();
    await this.transport.send("Target.closeTarget", { targetId: this.targetId });
    this.owner.pages.delete(this);
    this.detach();
  }
  ready() { return this.started ??= this.#open(); }
  async #open() {
    const { targetId } = await this.transport.send("Target.createTarget", {
      url: "about:blank", browserContextId: await this.owner.id(),
    });
    const { sessionId } = await this.transport.send("Target.attachToTarget", { targetId, flatten: true });
    this.sessionId = sessionId;
    this.targetId = targetId;
    this.transport.sessions.set(sessionId, (method, params) => this.#event(method, params, sessionId));
    const send = (method, params) => this.transport.send(method, params, sessionId);
    await Promise.all([
      send("Page.enable"), send("Runtime.enable"), send("Network.enable"), send("Log.enable"),
      send("Emulation.setDeviceMetricsOverride", this.metrics()),
      send("Emulation.setTouchEmulationEnabled", { enabled: Boolean(this.owner.options.hasTouch) }),
    ]);
    await send("Page.setLifecycleEventsEnabled", { enabled: true });
    await send("Target.setAutoAttach", {
      autoAttach: true, waitForDebuggerOnStart: true, flatten: true,
      filter: [{ type: "worker" }, { exclude: true }],
    });
  }
  async send(method, params, timeout) {
    await this.ready();
    return this.transport.send(method, params, this.sessionId, timeout);
  }
  metrics() {
    return { ...this.viewport, mobile: Boolean(this.owner.options.isMobile), deviceScaleFactor: this.owner.options.deviceScaleFactor ?? 1 };
  }
  async setViewportSize(viewport) {
    this.viewport = viewport;
    await this.send("Emulation.setDeviceMetricsOverride", this.metrics());
  }
  viewportSize() { return this.viewport; }
  url() { return this.location; }
  pageState(key) { return this.evaluate(key === "toHaveURL" ? () => location.href : () => document.title); }

  on(event, handler) {
    const list = this.handlers.get(event) ?? new Set();
    list.add(handler);
    this.handlers.set(event, list);
    return this;
  }
  emit(event, payload) {
    for (const handler of this.handlers.get(event) ?? []) {
      try { handler(payload); } catch (error) { this.errors.push(error); }
    }
  }
  checkEvents() { if (this.errors.length) throw this.errors[0]; }
  async #attachWorker(sessionId) {
    this.workers.add(sessionId);
    this.transport.sessions.set(sessionId, (method, params) => this.#event(method, params, sessionId));
    const send = (method, params) => this.transport.send(method, params, sessionId);
    try {
      await Promise.all([send("Runtime.enable"), send("Network.enable")]);
      if (this.blockedURLs.length) await send("Network.setBlockedURLs", { urls: this.blockedURLs });
    } finally {
      await send("Runtime.runIfWaitingForDebugger");
    }
  }
  #event(method, params, sessionId) {
    switch (method) {
      case "Target.attachedToTarget":
        this.#attachWorker(params.sessionId).catch(error => {
          if (this.workers.has(params.sessionId)) this.errors.push(error);
        });
        break;
      case "Target.detachedFromTarget":
        this.workers.delete(params.sessionId);
        this.transport.sessions.delete(params.sessionId);
        break;
      case "Page.frameNavigated":
        if (!params.frame.parentId) {
          this.mainFrame = params.frame.id;
          this.loader = params.frame.loaderId;
          this.location = params.frame.url + (params.frame.urlFragment ?? "");
        }
        break;
      case "Page.navigatedWithinDocument":
        if (params.frameId === this.mainFrame) this.location = params.url;
        break;
      case "Page.lifecycleEvent":
        if (params.name === "load") this.loaderStates.add(params.loaderId);
        break;
      case "Fetch.requestPaused":
        this.#intercept(params, sessionId).catch(error => {
          this.errors.push(error);
          void this.transport.send("Fetch.failRequest", { requestId: params.requestId, errorReason: "Failed" }, sessionId).catch(() => {});
        });
        break;
      case "Network.requestWillBeSent": this.emit("request", requestInfo(params.request)); break;
      case "Network.responseReceived":
        this.emit("response", { url: () => params.response.url, status: () => params.response.status,
          ok: () => params.response.status >= 200 && params.response.status < 300,
        });
        break;
      case "Runtime.consoleAPICalled":
        this.emit("console", {
          type: () => params.type,
          text: () => params.args.map(arg => arg.value === undefined ? arg.description : String(arg.value)).join(" "),
        });
        break;
      case "Log.entryAdded":
        this.emit("console", { type: () => params.entry.level, text: () => params.entry.text });
        break;
      case "Runtime.exceptionThrown":
        this.emit("pageerror", new Error(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text));
        break;
    }
  }

  async route(pattern, handler) {
    this.routes.unshift({ pattern: typeof pattern === "string" ? glob(pattern) : pattern, handler });
    if (this.routes.length === 1) {
      await this.ready();
      await this.#enableRoutes(this.sessionId);
    }
  }
  async blockRequests(pattern) {
    this.blockedURLs.push(pattern);
    await this.ready();
    await Promise.all([this.sessionId, ...this.workers].map(sessionId =>
      this.transport.send("Network.setBlockedURLs", { urls: this.blockedURLs }, sessionId)));
  }
  #enableRoutes(sessionId) {
    return this.transport.send("Fetch.enable", { patterns: [{ urlPattern: "*" }] }, sessionId);
  }
  async #intercept({ requestId, request }, sessionId) {
    const found = this.routes.find(({ pattern }) => pattern.test(request.url));
    const send = (suffix, params) => this.transport.send(`Fetch.${suffix}`, { requestId, ...params }, sessionId);
    const proceed = () => send("continueRequest");
    if (!found) return proceed();
    const fulfill = async ({ status, headers, contentType, json, body, response } = {}) => {
      const meta = new Headers(response?.headers);
      for (const [key, value] of Object.entries(headers ?? {})) meta.set(key, value);
      if (json !== undefined) {
        meta.set("content-type", contentType ?? "application/json");
        body = JSON.stringify(json);
      } else if (contentType) meta.set("content-type", contentType);
      meta.delete("content-length");
      meta.delete("content-encoding");
      if (!meta.has("access-control-allow-origin")) meta.set("access-control-allow-origin", "*");
      if (body === undefined && response) body = new Bytes(await response.arrayBuffer());
      return send("fulfillRequest", { responseCode: status ?? response?.status ?? 200,
        responseHeaders: [...meta].map(([name, value]) => ({ name, value })),
        body: body === undefined ? undefined : toBase64(body),
      });
    };
    if (request.method === "OPTIONS" && request.headers["Access-Control-Request-Method"]) {
      return fulfill({ status: 204, headers: {
        "access-control-allow-methods": request.headers["Access-Control-Request-Method"],
        "access-control-allow-headers": request.headers["Access-Control-Request-Headers"] ?? "*",
      } });
    }
    await found.handler({ request: () => requestInfo(request), fulfill, continue: proceed,
      abort: () => send("failRequest", { errorReason: "Aborted" }),
    });
  }

  #waitEvent(event, predicate, timeout = 30_000) {
    return new Promise((resolve, reject) => {
      const cleanup = () => { clearTimeout(timer); this.handlers.get(event)?.delete(listener); };
      const timer = setTimeout(() => { cleanup(); reject(new Error(`Timed out waiting for ${event}`)); }, timeout);
      const listener = value => {
        if (!predicate(value)) return;
        cleanup();
        resolve(value);
      };
      this.on(event, listener);
    });
  }
  waitForResponse(predicate, { timeout } = {}) { return this.#waitEvent("response", predicate, timeout); }
  waitForRequest(predicate, { timeout } = {}) { return this.#waitEvent("request", predicate, timeout); }

  async goto(url, options = {}) {
    const result = await this.send("Page.navigate", { url: new URL(url, this.baseURL).href });
    if (result.errorText) throw new Error(`${result.errorText} navigating to ${url}`);
    if (result.loaderId && options.waitUntil !== "commit") {
      await retry(() => this.loaderStates.has(result.loaderId), { timeout: options.timeout ?? 30_000, message: `Timed out loading ${url}` });
    }
    this.checkEvents();
  }
  async reload() {
    const previous = this.loader;
    await this.send("Page.reload");
    await retry(() => this.loader !== previous && this.loaderStates.has(this.loader), { timeout: 30_000, message: `Timed out reloading ${this.location}` });
  }
  waitForTimeout(milliseconds) { return sleep(milliseconds); }
  waitForFunction(callback, arg, options = {}) {
    const condition = `(async () => Boolean(await (${callback})(${JSON.stringify(arg)})))()`;
    return retry(() => this.evaluate(condition), { timeout: options.timeout ?? 30_000 });
  }
  async addInitScript(callback, arg) {
    const source = typeof callback === "function" ? `(${callback})(${JSON.stringify(arg)})` : callback;
    await this.send("Page.addScriptToEvaluateOnNewDocument", { source });
  }
  async evaluate(callback, arg) {
    const expression = typeof callback === "function" ? `(${callback})(${JSON.stringify(arg)})` : callback;
    const reply = await this.send("Runtime.evaluate", {
      expression, awaitPromise: true, serializationOptions: { serialization: "deep" }, userGesture: true,
    });
    if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
    return decodeValue(reply.result.deepSerializedValue);
  }
  locator(selector, options) { return new Locator(this).locator(selector, options); }
  getByRole(role, options) { return new Locator(this).getByRole(role, options); }
  getByText(text, options) { return new Locator(this).getByText(text, options); }
  getByLabel(text, options) { return new Locator(this).getByLabel(text, options); }

  async screenshot({ path, clip, style, scale } = {}) {
    const inject = () => this.evaluate(css => {
      const tag = document.createElement("style");
      tag.id = "browser-test-capture-style";
      tag.textContent = css;
      document.head.append(tag);
    }, style);
    if (style) await inject();
    try {
      const pixelRatio = this.owner.options.deviceScaleFactor ?? 1;
      if (scale === "css" && pixelRatio !== 1) clip ??= { x: 0, y: 0, ...this.viewport };
      const result = await this.send("Page.captureScreenshot", { format: "png", fromSurface: true,
        captureBeyondViewport: Boolean(clip), clip: clip ? { ...clip, scale: scale === "css" ? 1 / pixelRatio : 1 } : undefined,
      });
      const bytes = fromBase64(result.data);
      if (path) await writeFile(path, bytes);
      return bytes;
    } finally {
      if (style) await this.evaluate(() => document.getElementById("browser-test-capture-style")?.remove());
    }
  }

  async #installClock() {
    function install() {
      let elapsed = 0, next = 1;
      const nativeClock = Date.now.bind(Date), tasks = new Map();
      Date.now = () => nativeClock() + elapsed;
      for (const [start, clear, repeats] of [["setTimeout", "clearTimeout", false], ["setInterval", "clearInterval", true]]) {
        window[start] = (callback, delay = 0, ...args) => {
          const id = next++;
          tasks.set(id, { at: elapsed + Number(delay), callback, delay: Math.max(1, Number(delay)), repeats, args });
          return id;
        };
        window[clear] = id => tasks.delete(id);
      }
      window.__testFastForward = milliseconds => {
        elapsed += milliseconds;
        for (const [id, task] of [...tasks].sort((a, b) => a[1].at - b[1].at)) {
          if (task.at > elapsed || !tasks.has(id)) continue;
          if (task.repeats) task.at = elapsed + task.delay;
          else tasks.delete(id);
          task.callback(...task.args);
        }
      };
    }
    await this.addInitScript(install);
    await this.evaluate(install);
  }
}
