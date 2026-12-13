// MetaMesh carries room control and poses. WebRTC remains the media transport.
const magic = new TextEncoder().encode("repo-city-room/1");
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });
const limits = new Map([[1, 32768], [2, 32768], [3, 256], [5, 32768]]);
const stateDomain = encoder.encode("repo-city-room-state/1\0");
const MAX_SNAPSHOT = 768 * 1024;
const CHUNK_BYTES = 20 * 1024;

const fromBase64 = value => Uint8Array.from(atob(value.replaceAll("-", "+").replaceAll("_", "/")), char => char.charCodeAt(0));
const toBase64 = bytes => btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");

function joinBytes(...parts) {
  const result = new Uint8Array(parts.reduce((length, part) => length + part.byteLength, 0));
  let offset = 0;
  for (const part of parts) { result.set(part, offset); offset += part.byteLength; }
  return result;
}

function frame(kind, value) {
  const payload = encoder.encode(JSON.stringify(value));
  if (!payload.length || payload.length > limits.get(kind)) throw Error("Room request exceeds its size limit.");
  const header = new Uint8Array(magic.length + 5);
  header.set(magic);
  header[magic.length] = kind;
  new DataView(header.buffer).setUint32(magic.length + 1, payload.length);
  return joinBytes(header, payload);
}

function unframe(bytes, expected) {
  if (bytes.length <= magic.length + 5 || !magic.every((byte, index) => byte === bytes[index])) throw Error("Invalid room frame.");
  const kind = bytes[magic.length];
  const length = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength).getUint32(magic.length + 1);
  if (length !== bytes.length - magic.length - 5 || length > (limits.get(kind) ?? 0)) throw Error("Invalid room frame size.");
  const result = JSON.parse(decoder.decode(bytes.subarray(magic.length + 5)));
  if (result.error) {
    const error = Error(result.error);
    error.roomFailure = result.error;
    throw error;
  }
  if (kind !== expected) throw Error("Unexpected room frame.");
  return result;
}

const RPC_LIMIT = 32768 + magic.length + 5;
const DEADLINE = 8000;
// Fully qualified names with a trailing dot fail Safari's relay WebSocket handshake.
const PUBLIC_RELAYS = ["use1", "usw1", "euc1", "aps1"].map(region => `https://${region}-1.relay.n0.iroh.link`);
let roomHostModule;

function loadRoomHost() {
  roomHostModule ??= import("./mesh/room_host.js").then(async module => {
    await module.default();
    return module;
  }).catch(error => { roomHostModule = undefined; throw error; });
  return roomHostModule;
}

function deadline(promise) {
  let timer;
  return Promise.race([promise, new Promise((_, reject) => {
    timer = setTimeout(() => reject(Error("MetaMesh room request timed out.")), DEADLINE);
  })]).finally(() => clearTimeout(timer));
}

function roomRelay(value) {
  const url = new URL(value);
  if (/\.relay\.n0\.iroh(?:-canary\.iroh)?\.link\.$/.test(url.hostname)) {
    url.hostname = url.hostname.slice(0, -1);
  }
  return url.href;
}

export async function createRoomEndpoint(relay) {
  const { default: initialize, BrowserNode } = await import("./mesh/meta_mesh.js");
  await initialize();
  const node = await BrowserNode.start(undefined, relay ? [roomRelay(relay)] : PUBLIC_RELAYS);
  const ready = node.waitForRelayUrl();
  try { return { node, relay: await deadline(ready) }; }
  catch (error) {
    // The Rust future still borrows the node after the JavaScript deadline.
    void Promise.allSettled([node.close(), ready]).then(() => node.free()).catch(() => {});
    throw error;
  }
}

async function acceptPeers(node, authority) {
  const acceptor = await node.accept();
  const connected = new Set();
  let stopped = false;
  async function serve(peer) {
    try {
      while (!stopped) {
        const stream = await deadline(peer.acceptStream());
        try {
          const bytes = await deadline(stream.read(RPC_LIMIT));
          if (stopped) break;
          const response = authority.exchange(peer.remoteEndpointId, bytes, Date.now());
          await deadline(stream.send(response));
          await deadline(stream.closeSend());
        } finally { stream.free(); }
      }
    } catch { /* a disconnected, timed-out, or oversized stream ends this connection */ }
    finally { connected.delete(peer); try { await peer.close(); } finally { peer.free(); } }
  }
  void (async () => {
    try {
      while (!stopped) {
        const peer = await acceptor.accept();
        if (!peer) break;
        if (stopped || connected.size >= 64) { try { await peer.close(); } finally { peer.free(); } }
        else { connected.add(peer); void serve(peer).catch(() => {}); }
      }
    } catch { /* stopping the acceptor also wakes the pending accept */ }
    finally { acceptor.free(); }
  })();
  return async () => {
    if (stopped) return;
    stopped = true;
    await acceptor.close();
    await Promise.allSettled([...connected].map(peer => peer.close()));
  };
}

const memberLabel = id => id === "1" ? "Host" : `Participant ${id}`;

export async function openMeshRoom({ comparison = null, invitation, relay, iceServers = [{ urls: "stun:stun.l.google.com:19302" }], origin = location.origin }) {
  const module = await loadRoomHost();
  const invite = invitation ? JSON.parse(module.parseRoomInvitation(invitation)) : undefined;
  const { node, relay: advertisedRelay } = await createRoomEndpoint(invite?.relay ?? relay);
  let local, stopAccepting, link, closed = false;
  async function close() {
    if (closed) return;
    closed = true;
    await Promise.allSettled([stopAccepting?.(), link?.close()]);
    try { await node.close(); } finally { node.free(); local?.free(); }
  }
  try {
    let config, session;
    if (invite) config = { ...invite.scope, endpoint: invite.endpoint, relay: roomRelay(invite.relay), key: invite.key, invite: invite.invite };
    else {
      local = new module.RoomHost(node.endpointId, JSON.stringify(comparison), Date.now());
      const admission = JSON.parse(local.admission());
      config = { ...admission.scope, endpoint: node.endpointId, relay: advertisedRelay, key: admission.key };
      session = admission.session;
      stopAccepting = await acceptPeers(node, local);
    }
    link = await connectMeshRoom(node, config, local, session);
    const { room, member } = link.session();
    const manifest = { room, mesh: config, member: { id: member.account, login: memberLabel(member.account) }, ice_servers: iceServers };
    const invitations = {
      format: token => module.formatRoomInvitation(JSON.stringify({version: 1,
        scope: {room: config.room, comparison: config.comparison, authority: config.authority},
        endpoint: config.endpoint, relay: config.relay, key: config.key, invite: token,
      }), origin),
      parse(value) {
        const invite = JSON.parse(module.parseRoomInvitation(value));
        if (invite.scope.room !== config.room) throw Error("Invitation is for another room.");
        return invite.invite;
      },
    };
    return { manifest, close, openEvents: (receive, disconnected) => createMeshEvents(node, manifest, { link, local, invitations }, receive, disconnected) };
  } catch (error) { await close(); throw error; }
}

export async function invitationQr(link) {
  return (await loadRoomHost()).invitationQr(link);
}

async function connectMeshRoom(node, config, local, initial) {
  const key = await crypto.subtle.importKey("raw", fromBase64(config.key), "Ed25519", false, ["verify"]);
  let connection;
  if (!local) {
    connection = await deadline(node.dialRelay(config.endpoint, config.relay));
    if (connection.remoteEndpointId !== config.endpoint) {
      await connection.close(); connection.free();
      throw Error("Unexpected room authority endpoint.");
    }
  }
  let session = initial, closed = false, verifiedCursor = -1, verifiedIssue = 0;
  let tail = Promise.resolve(), queued = 0;

  async function exchange(kind, command) {
    if (closed) throw Error("Room connection is closed.");
    const bytes = frame(kind, { room: config.room, ticket: session?.ticket ?? null, command });
    if (local) return unframe(local.exchange(node.endpointId, bytes, Date.now()), kind);
    const stream = await deadline(connection.openStream());
    try {
      await deadline(stream.send(bytes));
      await deadline(stream.closeSend());
      return unframe(await deadline(stream.read(RPC_LIMIT)), kind);
    } finally { stream.free(); }
  }

  function request(kind, command) {
    if (queued >= 64) return Promise.reject(Error("Room connection is busy."));
    queued++;
    const result = tail.then(() => exchange(kind, command));
    tail = result.catch(() => {}).finally(() => { queued--; });
    return result;
  }

  async function snapshot() {
    const manifest = await request(2, { type: "state" });
    if (!Number.isSafeInteger(manifest.bytes) || manifest.bytes < 1 || manifest.bytes > MAX_SNAPSHOT
      || manifest.chunks !== Math.ceil(manifest.bytes / CHUNK_BYTES)) throw Error("Invalid room snapshot size.");
    const proof = fromBase64(manifest.proof.payload);
    if (proof.length > 1024 || !await crypto.subtle.verify("Ed25519", key, fromBase64(manifest.proof.signature), joinBytes(stateDomain, proof))) {
      throw Error("Room state signature does not match the invitation.");
    }
    const [version, room, comparison, authority, cursor, rosterDigest, stateDigest, issued, expiry] = JSON.parse(decoder.decode(proof));
    const now = Date.now();
    if (version !== 1 || room !== config.room || comparison !== config.comparison || authority !== config.authority
      || cursor !== manifest.cursor || !Number.isSafeInteger(cursor) || cursor < verifiedCursor || issued < verifiedIssue
      || !Number.isSafeInteger(issued) || !Number.isSafeInteger(expiry) || issued > now || now >= expiry || expiry - issued > 15000) {
      throw Error("Room state is stale or scoped to another room.");
    }
    const chunks = [];
    for (let chunk = 0; chunk < manifest.chunks; chunk++) {
      const { data } = await request(5, { type: "read_snapshot", cursor, chunk });
      const bytes = fromBase64(data);
      if (bytes.length !== Math.min(CHUNK_BYTES, manifest.bytes - chunk * CHUNK_BYTES)) throw Error("Invalid room snapshot chunk.");
      chunks.push(bytes);
    }
    const bytes = joinBytes(...chunks);
    if (Date.now() >= expiry || toBase64(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))) !== stateDigest) {
      throw Error("Room state no longer matches its signature.");
    }
    const state = JSON.parse(decoder.decode(bytes));
    const roster = encoder.encode(JSON.stringify(state.members));
    if (toBase64(new Uint8Array(await crypto.subtle.digest("SHA-256", roster))) !== rosterDigest) throw Error("Invalid room roster.");
    verifiedCursor = cursor; verifiedIssue = issued;
    return { state, expiry };
  }

  async function close() {
    closed = true;
    const current = connection;
    connection = undefined;
    if (current) { try { await current.close(); } finally { current.free(); } }
  }

  try {
    session ??= config.lease ? await request(1, { type: "resume", lease: config.lease })
      : await request(1, { type: "admit", invite: config.invite });
    return {
      member: session.member,
      request, snapshot, close,
      session() { return session; },
      async renew() { session.lease = (await request(1, { type: "renew" })).lease; },
    };
  } catch (error) {
    await close();
    if (error.roomFailure === "Access" && !initial && !config.lease) throw Error("Invitation is unavailable.");
    throw error;
  }
}

async function createMeshEvents(node, manifest, transport, receive, disconnected) {
  let link = transport.link;
  let closed = false, recovering = false, timer, renewal, cursor = -1, signalCursor = 0, sequence = 0;
  let validatedUntil = 0, refreshAt = 0, members = new Map(), pendingPose, pushing = false;
  const memberId = link.member.account;

  function roster() {
    receive({ type: "roster", members: [...members.values()].map(({ key, voice, voice_session, focus, pose }) => ({
      id: key.account, generation: key.generation, login: memberLabel(key.account),
      voice: { ...voice, session: voice_session }, focus, pose,
    })) });
  }

  function applyShared(event) {
    const change = event.change;
    if (change.type !== "shared") return;
    const { control } = change;
    if (control.type === "cue") receive({ type: "cue", seq: event.cursor, from: change.from.account, cue: control.anchor });
    else receive({ ...control, seq: event.cursor, from: change.from.account });
  }

  function apply(event) {
    if (event.cursor <= cursor) return;
    if (event.cursor !== cursor + 1) throw Error("Room events are out of order.");
    cursor = event.cursor;
    const change = event.change;
    if (change.type === "member") {
      const { member } = change;
      const prior = members.get(member.key.account);
      if (member.key.generation === prior?.key.generation) member.pose = prior.pose;
      members.set(member.key.account, member);
      roster();
    } else if (change.type === "removed") {
      members.delete(change.member.account);
      roster();
    } else if (change.type === "closed") {
      receive({ type: "closed", reason: "Host closed the room." });
    } else applyShared(event);
  }

  async function refresh() {
    const { state, expiry } = await link.snapshot();
    if (closed) return;
    if (state.closed) throw Object.assign(Error("Room closed."), { roomFailure: "Closed" });
    if (!state.members.some(member => member.key.account === memberId && member.key.generation === link.member.generation)) {
      throw Object.assign(Error("Room membership ended."), { roomFailure: "Membership" });
    }
    if (cursor !== state.cursor) {
      const prior = members;
      members = new Map(state.members.map(member => {
        const previous = prior.get(member.key.account);
        if (previous?.key.generation === member.key.generation) member.pose = previous.pose;
        return [member.key.account, member];
      }));
      cursor = state.cursor;
      for (const event of [...state.chat, ...state.cues, state.sketch].filter(Boolean).sort((a, b) => a.cursor - b.cursor)) applyShared(event);
      receive({ type: "collaboration", collaboration: state.collaboration ?? null });
      roster();
    }
    validatedUntil = expiry;
    refreshAt = Date.now() + 5000;
  }

  async function poll() {
    if (closed || recovering) return;
    try {
      if (Date.now() >= refreshAt) await refresh();
      const update = await link.request(2, { type: "sync", after: cursor });
      if (closed) return;
      if (update.snapshot_cursor !== undefined) await refresh();
      else update.events.forEach(apply);
      if (closed) return;
      if (Date.now() >= validatedUntil) throw Error("Room membership verification expired.");
      const { poses } = await link.request(2, { type: "take_poses" });
      for (const { from, pose } of poses) {
        const member = members.get(from.account);
        if (member?.key.generation === from.generation && (!member.pose || member.pose.pose_seq < pose.sequence)) {
          member.pose = { ...pose, pose_seq: pose.sequence };
          receive({ type: "pose", ...member.pose, from: from.account, generation: from.generation });
        }
      }
      if (members.get(memberId)?.voice.enabled) {
        const { signals } = await link.request(2, { type: "signals", after: signalCursor });
        for (const signal of signals) {
          signalCursor = signal.sequence;
          if (members.get(signal.from.account)?.key.generation === signal.from.generation) receive({ type: "signal", from: signal.from.account, signal: signal.signal });
        }
      }
    } catch (error) {
      if (closed) return;
      if (["Membership", "Closed", "Access"].includes(error.roomFailure)) {
        disconnected({ type: "removed", reason: "Room membership ended." });
        return;
      }
      if (error.roomFailure !== "Stale") await recover(error);
    } finally { if (!closed && !recovering) timer = setTimeout(poll, 80); }
  }

  async function recover(error) {
    if (closed || recovering) return;
    recovering = true;
    disconnected({ type: "reconnecting", reason: error.message });
    try {
      const saved = link.session();
      await link.close();
      const restored = await connectMeshRoom(node, { ...manifest.mesh, lease: saved.lease }, transport.local);
      if (closed) { await restored.close(); return; }
      link = restored;
      validatedUntil = 0; refreshAt = 0; signalCursor = 0;
      await refresh();
      disconnected({ type: "connected" });
    } catch (problem) {
      if (!closed) disconnected({ type: "removed", reason: problem.message });
    } finally { recovering = false; }
  }

  function scheduleRenewal() {
    renewal = setTimeout(async () => {
      try { await link.renew(); if (!closed) scheduleRenewal(); }
      catch (error) { if (!closed) disconnected({ type: "removed", reason: error.message }); }
    }, 240_000);
  }

  async function flushPose() {
    if (pushing || closed || recovering || Date.now() >= validatedUntil) return;
    pushing = true;
    try {
      while (pendingPose && !closed) {
        const pose = pendingPose;
        pendingPose = undefined;
        await link.request(3, { type: "pose", pose });
      }
    } finally { pushing = false; }
  }

  try { await refresh(); } catch (error) { await link.close(); throw error; }
  timer = setTimeout(poll, 0);
  scheduleRenewal();
  return {
    async invite() {
      const { invite } = await link.request(2, { type: "invite" });
      return { invite_url: transport.invitations.format(invite) };
    },
    revoke(invitation) {
      const id = transport.invitations.parse(invitation);
      return link.request(2, { type: "revoke_invite", id });
    },
    async send(event) {
      if (closed || recovering || Date.now() >= validatedUntil) throw Error("Room connection is unavailable.");
      const { type } = event;
      if (type === "pose") {
        pendingPose = { sequence: event.seq, position: event.position, forward: event.forward };
        return flushPose();
      }
      if (type === "signal") {
        const to = members.get(event.to)?.key;
        if (!to) throw Error("Voice recipient is unavailable.");
        return link.request(2, { type, to, signal: event.signal });
      }
      if (["leave", "close", "remove"].includes(type)) return link.request(2, event);
      const anchor = value => value ? { path: value.path, side: value.side ?? (value.before ? "before" : "after"), face: value.face,
        line: value.line ?? null, end_line: value.end_line ?? null } : null;
      let control;
      if (type === "focus" || type === "cue") control = { type, anchor: anchor(event[type]) };
      else if (type === "chat") control = { type, id: event.id, text: event.text };
      else if (type === "sketch") control = { type, title: event.title, source: event.source, format: event.format };
      else if (["start_collaboration", "publish_change", "accept_changes"].includes(type)) control = event;
      else if (type === "voice") control = { type, state: { enabled: !!event.enabled, speaking: !!event.speaking,
        agent_input: !!event.agent_input, share_with_agents: !!event.share_with_agents, agent_output: !!event.agent_output } };
      else return;
      return link.request(2, { type: "submit", sequence: ++sequence, control });
    },
    async close() { closed = true; clearTimeout(timer); clearTimeout(renewal); await link.close(); },
  };
}
