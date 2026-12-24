import { assert, test } from "./unit.mjs";
import { createReviewParty } from "./review-party-client.mjs";

const comparison = { owner: "a", repo: "b", head_sha: "a".repeat(40), base_sha: "b".repeat(40), layout_version: 1 };
function fixture(extra = {}) {
  const requests = [], jumps = [], sockets = [];
  class Socket {
    readyState = 1; sent = [];
    constructor() { sockets.push(this); }
    send(value) { this.sent.push(JSON.parse(value)); }
    close() { this.readyState = 3; }
    receive(data) { this.onmessage({ data: JSON.stringify(data) }); }
  }
  const result = { room: { id: "room", host_id: "me", comparison }, member: { id: "me", login: "alice" },  ice_servers: [{ urls: "turn:relay", username: "u", credential: "c" }] };
  const openEvents = async (_admission, receive, state) => {
    const socket = new Socket();
    socket.onmessage = ({ data }) => receive(JSON.parse(data));
    socket.onclose = ({ code, reason }) => {
      if (code === 4003) state({ type: "removed", reason });
      else {
        state({ type: "reconnecting" });
        extra.setTimeout?.(() => state({ type: "connected" }), 1000);
      }
    };
    return { async send(value) { socket.send(JSON.stringify(value)); }, async close() { socket.close(); } };
  };
  const client = createReviewParty({ async openRoom(input) {
    requests.push(input);
    return { manifest: result, openEvents: (...args) => openEvents(result, ...args), async close() {} };
  }, loadComparison: async value => { assert.deepEqual(value, comparison); }, navigate: value => jumps.push(value), setTimeout: () => 1, clearTimeout() {}, ...extra });
  return { client, requests, jumps, sockets };
}

test("Given a pinned comparison, creating a room never requests the microphone and follows only explicit selection", async () => {
  let captures = 0;
  const { client, requests, sockets, jumps } = fixture({ getUserMedia: async () => { captures++; } });
  await client.create(comparison);
  assert.deepEqual(requests[0].comparison, comparison);
  sockets[0].receive({ type: "roster", members: [{ id: "me", login: "alice" }, { id: "peer", login: "bob", focus: { path: "src/main.rs", face: "blame", side: "before", line: 9 } }] });
  assert.equal(captures, 0);
  assert.deepEqual(jumps, []);
  client.follow("peer");
  assert.deepEqual(jumps, [{ path: "src/main.rs", face: "blame", before: true, line: 9 }]);
  client.dispose();
});

test("Given ICE configuration, peer voice uses TURN and agent input requires both connection and each speaker's consent", async () => {
  const peers = [], attached = [], detached = [];
  let agentConnected = true;
  class Stream { constructor(tracks) { this.tracks = tracks; } getTracks() { return this.tracks; } getAudioTracks() { return this.tracks; } }
  const track = { stop() {}, clone() { return { stop() {} }; } };
  class Peer {
    constructor(config) { this.config = config; peers.push(this); }
    addTrack() {} close() { this.closed = true; }
    async createOffer() { return { type: "offer", sdp: "offer-sdp" }; }
    async setLocalDescription(description) { this.localDescription = description; }
  }
  const { client, sockets } = fixture({ RTCPeerConnection: Peer, MediaStream: Stream, getUserMedia: async () => new Stream([track]),
    playRemote: () => ({ play: async () => {}, remove() {} }),
    agentAdapter: { connected: () => agentConnected, attach: ({ participant }) => { attached.push(participant); return () => detached.push(participant); } },
  });
  await client.create(comparison);
  sockets[0].receive({ type: "roster", members: [{ id: "me", login: "alice" }, { id: "peer", login: "bob", voice: { enabled: true } }] });
  await client.enableVoice();
  assert.deepEqual(peers[0].config.iceServers, [{ urls: "turn:relay", username: "u", credential: "c" }]);
  client.setAgentInput(true);
  assert.deepEqual(attached, []);
  client.setShareWithAgents(true);
  assert.deepEqual(attached, ["me"]);
  peers[0].ontrack({ streams: [new Stream([track])], track });
  assert.ok(!attached.includes("peer"));
  sockets[0].receive({ type: "voice", from: "peer", enabled: true, share_with_agents: true });
  assert.ok(attached.includes("peer"));
  agentConnected = false;
  client.update({});
  assert.equal(client.state().agentInput, false);
  assert.ok(detached.includes("peer"));
  assert.equal(client.state().voice, true);
  client.dispose();
});

test("Given a pose burst, focus and cues stay independent and denied membership ends media", async () => {
  const { client, sockets } = fixture();
  await client.create(comparison); client.setLiveFocus(true);
  const pose = { position: [1, 2, 3], forward: [0, 0, -1] };
  for (let i = 0; i < 100; i++) client.update({ pose, focus: { path: "a.rs", before: false, face: "source", line: 1 } }, 1000 + i);
  assert.equal(sockets[0].sent.filter(value => value.type === "pose").length, 2);
  client.update({ focus: { path: "b.rs", before: true, face: "diff", line: 3 } }, 1100);
  client.shareCue();
  assert.equal(sockets[0].sent.at(-1).cue.path, "b.rs");
  sockets[0].onclose({ code: 4003, reason: "Removed" });
  assert.equal(client.state().room, undefined);
  assert.equal(client.state().status, "removed");
});

test("Agent output follows sharing state and has its own playback controls", async () => {
  const peers = [], played = [], inputTracks = [];
  class Stream { constructor(tracks) { this.tracks = tracks; } getAudioTracks() { return this.tracks; } getTracks() { return this.tracks; } }
  const localMicrophone = { stop() {}, clone: () => ({ stop() {} }) };
  class Peer {
    constructor() { peers.push(this); }
    addTrack() {} addTransceiver() {} close() {}
    async createOffer() { return { type: "offer", sdp: "audio" }; }
    async setLocalDescription(description) { this.localDescription = description; }
  }
  const { client, sockets } = fixture({
    RTCPeerConnection: Peer, MediaStream: Stream, getUserMedia: async () => new Stream([localMicrophone]),
    playRemote: (id, stream) => {
      const audio = { muted: false, volume: 1, play: async () => {}, remove() {} };
      played.push({ id, stream, audio });
      return audio;
    },
    agentAdapter: { connected: () => true, attach: ({ stream }) => { inputTracks.push(...stream.getTracks()); } },
  });
  await client.create(comparison);
  const member = { id: "peer", login: "bob", voice: { enabled: true, share_with_agents: true } };
  sockets[0].receive({ type: "roster", members: [{ id: "me" }, member] });
  await client.enableVoice();
  client.setAgentInput(true);

  const microphone = { id: "mic" }, agent = { id: "repo-city-agent-voice" };
  peers[0].ontrack({ streams: [new Stream([microphone])], track: microphone });
  peers[0].ontrack({ streams: [new Stream([agent])], track: agent });
  assert.equal(played[1].audio.muted, true);
  sockets[0].receive({ type: "voice", from: "peer", enabled: true, share_with_agents: true, agent_output: true });
  assert.equal(played[1].audio.muted, false);
  client.setAgentVolume("peer", 30);
  client.mute("peer", true);
  assert.equal(played[1].audio.volume, 0.3);
  assert.equal(played[1].audio.muted, false);
  assert.equal(played[0].audio.muted, true);
  assert.ok(inputTracks.includes(microphone));
  assert.ok(!inputTracks.includes(agent));
  sockets[0].receive({ type: "voice", from: "peer", enabled: true, share_with_agents: true });
  assert.equal(played[1].audio.muted, true);
  client.dispose();
});

test("Given rejected access, joining leaves no socket or microphone active", async () => {
  const { client, sockets } = fixture({ async openRoom() { throw Error("Invitation is unavailable."); } });
  await assert.rejects(client.join("https://example.test/#room=revoked"), /Invitation is unavailable/);
  assert.equal(sockets.length, 0);
  assert.equal(client.state().status, "error");
});

test("Given permission denial, voice fails while membership and navigation remain usable", async () => {
  const { client } = fixture({ getUserMedia: async () => { throw new Error("Permission denied"); } });
  await client.create(comparison);
  await assert.rejects(client.enableVoice(), /Permission denied/);
  assert.equal(client.state().status, "connected");
  assert.equal(client.state().voice, false);
  client.dispose();
});

test("Given local capture, push-to-talk gates only party track and focus loss stops capture", async () => {
  const partyTrack = { enabled: true, stop() { this.stopped = true; } };
  const micTrack = { stop() { this.stopped = true; }, clone() { return partyTrack; } };
  const stream = { getAudioTracks: () => [micTrack], getTracks: () => [micTrack] };
  const { client } = fixture({ getUserMedia: async () => stream, MediaStream: class { constructor(tracks) { this.tracks = tracks; } getTracks() { return this.tracks; } } });
  await client.create(comparison);
  await client.enableVoice();
  assert.equal(partyTrack.enabled, false);
  client.talk(true); assert.equal(partyTrack.enabled, true);
  client.suspend();
  assert.equal(micTrack.stopped, true);
  assert.equal(partyTrack.stopped, true);
  assert.equal(client.state().voice, false);
  assert.equal(client.state().status, "connected");
  client.dispose();
});

for (const transition of ["disable", "suspend", "reconnect", "leave", "dispose"]) {
  test(`Given pending microphone permission, ${transition} stops a late stream and allows no duplicate request`, async () => {
    let complete, reconnect, requests = 0;
    const track = { stopped: false, stop() { this.stopped = true; } };
    const stream = { getTracks: () => [track], getAudioTracks: () => [track] };
    const { client, sockets } = fixture({
      MediaStream: class { getTracks() { return []; } },
      getUserMedia() { requests++; return new Promise(resolve => { complete = resolve; }); },
      setTimeout(callback) { reconnect = callback; },
    });
    await client.create(comparison);
    const enabling = client.enableVoice();
    const duplicate = client.enableVoice();
    assert.equal(requests, 1);
    if (transition === "disable") client.disableVoice();
    if (transition === "suspend") client.suspend();
    if (transition === "leave") await client.leave();
    if (transition === "dispose") client.dispose();
    if (transition === "reconnect") {
      sockets[0].onclose({ code: 1006 });
      await client.enableVoice();
      reconnect();
    }
    const canceled = client.enableVoice();
    assert.equal(requests, 1);
    complete(stream);
    await Promise.all([enabling, duplicate, canceled]);
    assert.equal(track.stopped, true);
    assert.equal(client.state().voice, false);
    assert.ok(!sockets[0].sent.some(value => value.type === "voice" && value.enabled));
    client.dispose();
  });
}

test("Given a canceled permission request, later denial stays silent and voice can be enabled again", async () => {
  let reject;
  const track = { clone: () => ({ stop() {} }), stop() {} };
  const stream = { getTracks: () => [track], getAudioTracks: () => [track] };
  const { client } = fixture({
    MediaStream: class { getTracks() { return []; } },
    getUserMedia() {
      if (reject) return Promise.resolve(stream);
      return new Promise((_resolve, fail) => { reject = fail; });
    },
  });
  await client.create(comparison);
  const pending = client.enableVoice();
  client.suspend();
  reject(new Error("Permission denied"));
  await pending;
  assert.equal(client.state().error, "");
  await client.enableVoice();
  assert.equal(client.state().voice, true);
  client.dispose();
});

test("Given an unavailable pinned comparison, reconnect keeps the comparison error and navigation disabled", async () => {
  let reconnect;
  const { client, sockets, jumps } = fixture({
    async loadComparison() { throw new Error("Pinned comparison unavailable."); },
    setTimeout(callback) { reconnect = callback; },
  });
  await client.join("https://example.test/#room=pinned");
  sockets[0].onclose({ code: 1006 });
  reconnect();
  client.followCue({ path: "src/lib.rs", line: 1 });
  client.update({ pose: { position: [1, 2, 3], forward: [0, 0, -1] } }, 1000);
  assert.equal(client.state().status, "connected");
  assert.equal(client.state().reviewReady, false);
  assert.equal(client.state().error, "Pinned comparison unavailable.");
  assert.deepEqual(jumps, []);
  assert.ok(!sockets[0].sent.some(value => value.type === "pose"));
  client.dispose();
});

test("Room microphone mute blocks push-to-talk across reconnect without stopping agent input", async () => {
  const partyTrack = { enabled: false, stop() {} };
  const micTrack = { enabled: true, stop() {}, clone: () => partyTrack };
  class Stream { constructor(tracks) { this.tracks = tracks; } getAudioTracks() { return this.tracks; } getTracks() { return this.tracks; } }
  const timers = new Map(), routes = new Set();
  const { client, sockets } = fixture({
    MediaStream: Stream, getUserMedia: async () => new Stream([micTrack]),
    setTimeout: (callback, delay) => { timers.set(delay, callback); return delay; },
    agentAdapter: { connected: () => true, attach: ({ participant }) => { routes.add(participant); return () => routes.delete(participant); } },
  });
  await client.create(comparison);
  await client.enableVoice();
  client.setShareWithAgents(true);
  client.setAgentInput(true);
  client.talk(true);
  assert.equal(partyTrack.enabled, true);

  client.setRoomMicrophoneMuted(true);
  assert.equal(partyTrack.enabled, false);
  assert.equal(client.state().speaking, false);
  assert.equal(micTrack.enabled, true);
  assert.deepEqual([...routes], ["me"]);
  client.talk(true);
  assert.equal(partyTrack.enabled, false);

  sockets[0].onclose({ code: 1006 });
  await timers.get(1000)();
  await client.enableVoice();
  assert.equal(client.state().roomMicrophoneMuted, true);
  client.talk(true);
  assert.equal(partyTrack.enabled, false);
  client.setRoomMicrophoneMuted(false);
  assert.equal(partyTrack.enabled, false);
  client.talk(true);
  assert.equal(partyTrack.enabled, true);
  client.dispose();
});

test("Stale pose packets and removed peers cannot update the scene", async () => {
  const { client, sockets } = fixture();
  await client.create(comparison);
  const guest = { id: "2", login: "guest" };
  sockets[0].receive({ type: "roster", members: [{ id: "me" }, guest] });
  const pose = { type: "pose", from: "2", pose_seq: 2, position: [1, 2, 3], forward: [0, 0, -1] };
  sockets[0].receive(pose);
  sockets[0].receive({ ...pose, pose_seq: 1, position: [0, 0, 0] });
  assert.deepEqual(client.state().members[1].pose, pose);
  sockets[0].receive({ type: "roster", members: [{ id: "me" }] });
  sockets[0].receive({ ...pose, pose_seq: 3 });
  assert.equal(client.state().members.length, 1);
  client.dispose();
});
