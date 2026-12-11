import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash, createPublicKey, randomBytes, verify } from "node:crypto";
import { once } from "node:events";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";
import { echo, measure } from "./measure.mjs";

const HERE = fileURLToPath(new URL(".", import.meta.url));
const ROOT = fileURLToPath(new URL("../../", import.meta.url));
const WASM = "sdk/packages/mesh-transport/transport-wasm";
const TIMEOUT_MS = 20_000;
const RELAY_BYTES_PER_SECOND = 96 * 1024;

async function deadline(promise, label, timeout = TIMEOUT_MS) {
  let timer;
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(`${label} timed out`)), timeout);
    })]);
  } finally {
    clearTimeout(timer);
  }
}

function nativeLab(binary) {
  const child = spawn(binary, { stdio: ["pipe", "pipe", "inherit"] });
  const messages = createInterface({ input: child.stdout });
  const pending = new Map();
  let nextId = 0;
  let failure;
  let readyResolve;
  let readyReject;
  const ready = new Promise((resolve, reject) => {
    readyResolve = resolve;
    readyReject = reject;
  });
  function fail(error) {
    failure = error;
    readyReject(error);
    for (const waiter of pending.values()) waiter.reject(error);
    pending.clear();
  }
  child.on("error", fail);
  child.stdin.on("error", fail);
  child.on("exit", (code, signal) => fail(new Error(`Native lab exited (${code ?? signal})`)));
  messages.on("line", line => {
    try {
      const { id, value, error, relay } = JSON.parse(line);
      if (relay) readyResolve(relay);
      const waiter = pending.get(id);
      if (waiter) error ? waiter.reject(new Error(error)) : waiter.resolve(value);
      pending.delete(id);
    } catch (error) {
      fail(error);
    }
  });
  return {
    ready: deadline(ready, "Native relay startup"),
    async call(op, options = {}) {
      if (failure) throw failure;
      const id = ++nextId;
      try {
        return await deadline(new Promise((resolve, reject) => {
          pending.set(id, { resolve, reject });
          child.stdin.write(`${JSON.stringify({ id, op, ...options })}\n`);
        }), `Native ${op}`);
      } finally {
        pending.delete(id);
      }
    },
    async stop() {
      if (child.exitCode !== null || child.signalCode !== null || !child.pid) return;
      const exited = once(child, "exit");
      child.kill();
      await deadline(exited, "Native lab shutdown");
    },
  };
}

async function browserAssets(stage) {
  const html = Buffer.from('<meta charset="utf-8"><script type="module" src="/browser.mjs"></script>');
  const files = new Map([
    ["/", ["text/html", html]],
    ["/browser.mjs", ["text/javascript", await readFile(join(HERE, "browser.mjs"))]],
    ["/sdk/meta_mesh.js", ["text/javascript", await readFile(join(stage, WASM, "meta_mesh.js"))]],
    ["/sdk/meta_mesh_bg.wasm", ["application/wasm", await readFile(join(stage, WASM, "meta_mesh_bg.wasm"))]],
  ]);
  const server = createServer((request, response) => {
    const file = files.get(request.url);
    if (!file) return response.writeHead(404).end();
    response.writeHead(200, { "Content-Type": file[0] }).end(file[1]);
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return { url: `http://127.0.0.1:${server.address().port}`, stop: () => server.close() };
}

async function browserPeer(browser, url, relay, name) {
  const page = await browser.newPage();
  page.on("pageerror", error => console.error(`[${name}] ${error}`));
  await page.goto(url);
  await page.waitForFunction(() => window.meshLab, null, { timeout: TIMEOUT_MS });
  const call = (op, options) => deadline(page.evaluate(({ op, options }) => window.meshLab[op](options),
    { op, options }), `${name} ${op}`);
  return { name, endpoint: await call("start", relay), call };
}

function linker(native, relay) {
  let sequence = 0;
  return async function dial(from, to, mode) {
    const link = `link-${++sequence}`;
    const direct = mode === "direct";
    const label = `${from.name} → ${to.name} (${mode})`;
    if (from.call) {
      const connected = await from.call("dial", { peer: to.endpoint, link, direct, relay });
      assert.equal(connected.remote, to.endpoint, `${label} authenticated endpoint`);
      assert.equal(connected.transport, direct ? "webrtc" : "irohRelay", `${label} route`);
      return {
        label, exchange: data => from.call("exchange", { link, data }), close: () => from.call("close", link),
      };
    }
    if (direct) assert(to.ip, `${to.name} did not advertise a loopback socket`);
    await native.call("dial", { name: from.name, peer: to.endpoint, ip: direct ? to.ip : null, link });
    return {
      label, exchange: data => native.call("exchange", { link, data }), close: () => native.call("close", { link }),
    };
  };
}

async function verifyPair(dial, native, from, to, mode) {
  const before = (await native.call("relay_stats")).forwarded;
  const bytes = 32_768;
  for (const [sender, receiver] of [[from, to], [to, from]]) {
    const link = await dial(sender, receiver, mode);
    try {
      await echo(link, randomBytes(bytes));
    } finally {
      await link.close();
    }
  }
  const forwarded = (await native.call("relay_stats")).forwarded - before;
  if (mode === "relay") assert(forwarded >= 4 * bytes, "Relay did not forward both exchanges and responses");
  return { mode, testedBytes: 4 * bytes, relayForwardedBytes: forwarded };
}

async function verifyRoom(dial, peers) {
  const links = [];
  try {
    for (const sender of peers) {
      for (const receiver of peers) {
        if (sender === receiver) continue;
        links.push({ sender, receiver, link: await dial(sender, receiver, "relay") });
      }
    }
    const send = ({ sender, receiver, link }, seq) => echo(link,
      Buffer.from(JSON.stringify({ kind: "cue", seq, from: sender.name, to: receiver.name })));
    await Promise.all(links.map(entry => send(entry, 1)));
    const first = links[0];
    await first.link.close();
    first.link = await dial(first.sender, first.receiver, "relay");
    await Promise.all(links.map(entry => send(entry, 2)));
    return { peers: peers.length, directedLinks: links.length, reconnects: 1 };
  } finally {
    await Promise.allSettled(links.map(({ link }) => link.close()));
  }
}

const roomMagic = Buffer.from("repo-city-room/1");
const roomKinds = { admission: 1, control: 2, pose: 3, snapshot: 5 };

async function roomRequest(link, kind, command, ticket = null) {
  const body = Buffer.from(JSON.stringify({ room: link.room, ticket, command }));
  const header = Buffer.concat([roomMagic, Buffer.alloc(5)]);
  header[roomMagic.length] = roomKinds[kind];
  header.writeUInt32BE(body.length, roomMagic.length + 1);
  const response = Buffer.from(await link.exchange(Buffer.concat([header, body]).toString("base64")), "base64");
  assert(response.subarray(0, roomMagic.length).equals(roomMagic));
  const payload = response.subarray(header.length);
  assert.equal(response.readUInt32BE(roomMagic.length + 1), payload.length);
  const value = JSON.parse(payload);
  if (value.error) throw new Error(value.error);
  assert.equal(response[roomMagic.length], roomKinds[kind]);
  return value;
}

async function roomSnapshot(link, session, rawKey) {
  const manifest = await roomRequest(link, "control", { type: "state" }, session.ticket);
  assert(manifest.bytes <= 768 * 1024);
  assert.equal(manifest.chunks, Math.ceil(manifest.bytes / (20 * 1024)));
  const chunks = [];
  for (let chunk = 0; chunk < manifest.chunks; chunk++) {
    const response = await roomRequest(link, "snapshot", { type: "read_snapshot", cursor: manifest.cursor, chunk }, session.ticket);
    chunks.push(Buffer.from(response.data, "base64url"));
  }
  const snapshot = Buffer.concat(chunks);
  assert.equal(snapshot.length, manifest.bytes);
  const statePayload = Buffer.from(manifest.proof.payload, "base64url");
  const publicKey = createPublicKey({ format: "der", type: "spki", key: Buffer.concat([
    Buffer.from("302a300506032b6570032100", "hex"), Buffer.from(rawKey, "base64url"),
  ]) });
  assert(verify(null, Buffer.concat([Buffer.from("repo-city-room-state/1\0"), statePayload]), publicKey,
    Buffer.from(manifest.proof.signature, "base64url")));
  const [version, room, comparison, authority, cursor, , digest, issued, expiry] = JSON.parse(statePayload);
  const state = JSON.parse(snapshot);
  assert.deepEqual([version, room, comparison, authority, cursor], [1, state.scope.room, state.scope.comparison, state.scope.authority, state.cursor]);
  assert(issued <= Date.now() && Date.now() < expiry && expiry - issued <= 15_000);
  assert.equal(createHash("sha256").update(snapshot).digest("base64url"), digest);
  return state;
}

async function verifyAuthorizedRoom(dial, native, nativeHost, browserGuest, browserOther) {
  const authority = { name: "room authority", ...await native.call("start_room", { host: nativeHost.name }) };
  const host = await dial(nativeHost, authority, "relay");
  host.room = authority.scope.room;
  let guest, other, resumed;
  try {
    guest = await dial(browserGuest, authority, "relay");
    other = await dial(browserOther, authority, "relay");
    guest.room = other.room = authority.scope.room;
    await assert.rejects(() => roomRequest(guest, "control", { type: "state" }), /Membership/);
    const { invite } = await roomRequest(host, "control", { type: "invite" }, authority.host.ticket);
    const session = await roomRequest(guest, "admission", { type: "admit", invite });
    await assert.rejects(() => roomRequest(other, "admission", { type: "admit", invite }), /Access/);
    await assert.rejects(() => roomRequest(other, "admission", { type: "resume", lease: session.lease }), /Access/);
    const snapshot = await roomSnapshot(guest, session, authority.key);
    assert.deepEqual(snapshot.members.map(row => row.key.account), ["1", "2"]);
    const say = { type: "submit", sequence: 1, control: { type: "chat", id: "hello", text: "Review this room." } };
    const accepted = await roomRequest(guest, "control", say, session.ticket);
    assert.deepEqual(await roomRequest(guest, "control", say, session.ticket), accepted);
    const update = await roomRequest(host, "control", { type: "sync", after: snapshot.cursor }, authority.host.ticket);
    assert.equal(update.events[0].change.control.text, say.control.text);
    await roomRequest(guest, "pose", { type: "pose", pose: { sequence: 2, position: [1, 2, 3], forward: [0, 0, 1] } }, session.ticket);
    const poses = await roomRequest(host, "control", { type: "take_poses" }, authority.host.ticket);
    assert.equal(poses.poses[0].pose.sequence, 2);

    resumed = await dial(browserGuest, authority, "relay");
    resumed.room = authority.scope.room;
    const rejoined = await roomRequest(resumed, "admission", { type: "resume", lease: session.lease });
    assert.deepEqual(rejoined.member, session.member);
    await assert.rejects(() => roomRequest(guest, "control", { type: "state" }, session.ticket), /Membership/);
    await roomRequest(host, "control", { type: "remove", account: "2" }, authority.host.ticket);
    await assert.rejects(() => roomRequest(resumed, "control", { type: "state" }, rejoined.ticket), /Membership/);
    await assert.rejects(() => roomRequest(resumed, "admission", { type: "resume", lease: rejoined.lease }), /Membership/);
    return { signedSnapshot: true, inviteReplayRejected: true, wrongEndpointRejected: true, chatDeduplicated: true, poses: 1, reconnectRevoked: true };
  } finally {
    await Promise.allSettled([host, guest, other, resumed].filter(Boolean).map(link => link.close()));
  }
}

async function verifyMedia(dial, native, from, to, mode) {
  const link = await dial(from, to, mode);
  try {
    const opus = (await native.call("audio")).map(data => Buffer.from(data, "base64"));
    const baseline = await measure(link, opus, false);
    const before = await native.call("relay_stats");
    if (mode === "relay") await native.call("rate", { bytes_per_second: RELAY_BYTES_PER_SECOND });
    const loaded = await measure(link, opus, true);
    const limitedBytes = (await native.call("relay_stats")).rate_limited - before.rate_limited;
    const issues = [];
    if (mode === "relay" && limitedBytes === 0) issues.push("Bulk workload did not trigger relay rate limiting");
    if (baseline.pose.received === 0 || baseline.audio.received === 0) issues.push("A baseline lane received no samples");
    if (loaded.pose.received === 0 || loaded.audio.received === 0) issues.push("A loaded lane received no samples");
    return { baseline, loaded, relayBytesPerSecond: mode === "relay" ? RELAY_BYTES_PER_SECOND : null,
      relayRateLimitedBytes: limitedBytes, issues };
  } finally {
    await native.call("rate", { bytes_per_second: null });
    await link.close();
  }
}

async function runMatrix(stage, binary) {
  const native = nativeLab(binary);
  let staticServer;
  let browser;
  const results = [];
  async function check(name, run) {
    try {
      const result = await run();
      results.push({ name, status: result.issues?.length ? "failed" : "passed", result });
    } catch (error) {
      results.push({ name, status: "failed", error: error.message });
    }
    console.log(JSON.stringify(results.at(-1)));
  }
  try {
    const relay = await native.ready;
    const dial = linker(native, relay);
    const start = async (name, relay) => ({ name, ...await native.call("start", { name, relay }) });
    const directA = await start("direct-a", false);
    const directB = await start("direct-b", false);
    await check("native/native direct QUIC", () => verifyPair(dial, native, directA, directB, "direct"));
    const nativeA = await start("native-a", true);
    const nativeB = await start("native-b", true);
    await check("native/native Mesh relay", () => verifyPair(dial, native, nativeA, nativeB, "relay"));
    await check("native/native direct media probe", () => verifyMedia(dial, native, directA, directB, "direct"));
    await check("native/native relayed media probe", () => verifyMedia(dial, native, nativeA, nativeB, "relay"));

    const require = createRequire(join(ROOT, "web/package.json"));
    const { chromium } = require("@playwright/test");
    staticServer = await browserAssets(stage);
    browser = await chromium.launch({ channel: process.env.REPO_CITY_MESH_CHROME_CHANNEL,
      args: ["--host-resolver-rules=MAP stun.l.google.com ~NOTFOUND"] });
    const a = await browserPeer(browser, staticServer.url, relay, "browser-a");
    const b = await browserPeer(browser, staticServer.url, relay, "browser-b");
    await check("browser/browser direct WebRTC", () => verifyPair(dial, native, a, b, "direct"));
    await check("browser/browser Mesh relay", () => verifyPair(dial, native, a, b, "relay"));
    await check("browser/native Mesh relay", () => verifyPair(dial, native, a, nativeA, "relay"));
    await check("browser/native direct dependency gap", async () => {
      await assert.rejects(a.call("dial", { peer: nativeA.endpoint, link: "mixed-direct", direct: true, relay }),
        /bootstrap|protocol|ALPN|handshake/i);
      return { result: "NativeNode did not negotiate the browser WebRTC bootstrap protocol" };
    });
    await check("three-peer mixed room and reconnect", () => verifyRoom(dial, [a, b, nativeA]));
    await check("signed MetaMesh room admission, chat, pose and revocation", () => verifyAuthorizedRoom(dial, native, nativeA, a, b));
    await check("browser/browser direct media probe", () => verifyMedia(dial, native, a, b, "direct"));
    await check("browser/browser relayed media probe", () => verifyMedia(dial, native, a, b, "relay"));
    await check("browser/native relayed media probe", () => verifyMedia(dial, native, a, nativeA, "relay"));
    await check("native/browser relayed media probe", () => verifyMedia(dial, native, nativeA, a, "relay"));
    assert(results.every(result => result.status === "passed"), "One or more MetaMesh checks failed");
  } finally {
    try {
      await browser?.close();
    } finally {
      staticServer?.stop();
      await native.stop();
    }
  }
}

const args = process.argv.slice(2);
const checkOnly = args[0] === "--check";
if (checkOnly) args.shift();
assert(args.length <= 1, "Usage: node fixtures/metamesh-interop/run.mjs [--check] [MetaMesh checkout]");
const checkout = resolve(args[0] ?? join(ROOT, "../mesh"));
const stage = await mkdtemp(join(tmpdir(), "repo-city-mesh-"));
try {
  execFileSync("sh", [join(HERE, "prepare.sh"), stage, checkout], { stdio: "inherit" });
  const wasm = await WebAssembly.compile(await readFile(join(stage, WASM, "meta_mesh_bg.wasm")));
  const exports = new Set(WebAssembly.Module.exports(wasm).map(entry => entry.name));
  for (const name of ["browsernode_start", "browsernode_dialWebRtc", "browsernode_dialRelay", "browserstream_read"]) {
    assert(exports.has(name), `Pinned WASM is missing ${name}`);
  }
  if (checkOnly) {
    const sdk = await import(pathToFileURL(join(stage, WASM, "meta_mesh.js")).href);
    sdk.initSync({ module: wasm });
    assert.equal(typeof sdk.BrowserNode.start, "function");
    execFileSync(process.execPath, ["--test", join(HERE, "measure.test.mjs")], { stdio: "inherit" });
  }
  console.log(`MetaMesh ${(await readFile(join(HERE, "mesh.rev"), "utf8")).trim()}`);

  const target = resolve(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target/metamesh-interop"));
  execFileSync("cargo", [checkOnly ? "test" : "build", "--locked", "--manifest-path", join(stage, "fixture/Cargo.toml")],
    { stdio: "inherit", env: { ...process.env, CARGO_TARGET_DIR: target } });
  if (!checkOnly) await runMatrix(stage, join(target, "debug/repo-city-mesh-interop"));
} finally {
  await rm(stage, { recursive: true, force: true });
}
