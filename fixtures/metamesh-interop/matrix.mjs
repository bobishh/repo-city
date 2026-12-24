import initialize, { BrowserNode } from "/sdk/meta_mesh.js";
import { assert, concat, decode, randomBytes, utf8 } from "./browser-checks.mjs";
import { echo, measure } from "./measure.mjs";
import { measureTests } from "./measure.test.mjs";

const TIMEOUT_MS = 20_000;
const RELAY_BYTES_PER_SECOND = 96 * 1024;

async function deadline(promise, label) {
  let timer;
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(`${label} timed out`)), TIMEOUT_MS);
    })]);
  } finally {
    clearTimeout(timer);
  }
}

async function post(path, payload) {
  const response = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  if (!response.ok) throw new Error(`${path} returned HTTP ${response.status}`);
  return response.json();
}

const native = {
  async call(op, options = {}) {
    const { value, error } = await deadline(post("/native", { op, ...options }), `Native ${op}`);
    if (error) throw new Error(error);
    return value;
  },
};

async function browserPeer(relay, name) {
  const frame = document.createElement("iframe");
  frame.hidden = true;
  frame.src = "/peer";
  await deadline(new Promise(resolve => {
    frame.addEventListener("load", resolve, { once: true });
    document.body.append(frame);
  }), `${name} page`);
  const { meshLab } = frame.contentWindow;
  assert(meshLab, `${name} did not initialize the SDK`);
  const call = (op, options) => deadline(meshLab[op](options), `${name} ${op}`);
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
      utf8(JSON.stringify({ kind: "cue", seq, from: sender.name, to: receiver.name })));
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

const roomMagic = utf8("repo-city-room/1");
const roomKinds = { admission: 1, control: 2, pose: 3, snapshot: 5 };

async function roomRequest(link, kind, command, ticket = null) {
  const body = utf8(JSON.stringify({ room: link.room, ticket, command }));
  const header = concat(roomMagic, new Uint8Array(5));
  header[roomMagic.length] = roomKinds[kind];
  new DataView(header.buffer).setUint32(roomMagic.length + 1, body.length);
  const response = Uint8Array.fromBase64(await link.exchange(concat(header, body).toBase64()));
  assert.equal(decode(response.subarray(0, roomMagic.length)), decode(roomMagic));
  const payload = response.subarray(header.length);
  assert.equal(new DataView(response.buffer).getUint32(roomMagic.length + 1), payload.length);
  const value = JSON.parse(decode(payload));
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
    chunks.push(fromBase64Url(response.data));
  }
  const snapshot = concat(...chunks);
  assert.equal(snapshot.length, manifest.bytes);
  const statePayload = fromBase64Url(manifest.proof.payload);
  const publicKey = await crypto.subtle.importKey("raw", fromBase64Url(rawKey), "Ed25519", false, ["verify"]);
  assert(await crypto.subtle.verify("Ed25519", publicKey, fromBase64Url(manifest.proof.signature),
    concat(utf8("repo-city-room-state/1\0"), statePayload)));
  const [version, room, comparison, authority, cursor, , digest, issued, expiry] = JSON.parse(decode(statePayload));
  const state = JSON.parse(decode(snapshot));
  assert.deepEqual([version, room, comparison, authority, cursor], [1, state.scope.room, state.scope.comparison, state.scope.authority, state.cursor]);
  assert(issued <= Date.now() && Date.now() < expiry && expiry - issued <= 15_000);
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", snapshot));
  assert.equal(hash.toBase64({ alphabet: "base64url", omitPadding: true }), digest);
  return state;
}

const fromBase64Url = (text) => Uint8Array.fromBase64(text, { alphabet: "base64url" });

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
    const opus = (await native.call("audio")).map(data => Uint8Array.fromBase64(data));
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

async function runMatrix(results) {
  async function check(name, run) {
    try {
      const result = await run();
      results.push({ name, status: result.issues?.length ? "failed" : "passed", result });
    } catch (error) {
      results.push({ name, status: "failed", error: error.message });
    }
  }
  const { relay } = await (await fetch("/relay")).json();
  assert(relay, "Native startup returned no relay URL");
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

  const a = await browserPeer(relay, "browser-a");
  const b = await browserPeer(relay, "browser-b");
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
}

// Compile the archived SDK before starting any peer so the matrix and check mode
// both catch an incomplete archive or changed exports.
const results = [];
try {
  const response = await fetch("/sdk/meta_mesh_bg.wasm");
  const wasm = await WebAssembly.compileStreaming(response);
  const exports = new Set(WebAssembly.Module.exports(wasm).map(entry => entry.name));
  for (const name of ["browsernode_start", "browsernode_dialWebRtc", "browsernode_dialRelay", "browserstream_read"]) {
    assert(exports.has(name), `Pinned WASM is missing ${name}`);
  }
  if (location.search === "?check") {
    await initialize({ module_or_path: wasm });
    assert.equal(typeof BrowserNode.start, "function");
    await measureTests();
    results.push({ name: "pinned WASM and media probe checks", status: "passed" });
  } else {
    await runMatrix(results);
  }
  await post("/result", { ok: true, results });
} catch (error) {
  await post("/result", { ok: false, error: error.message, results });
}
