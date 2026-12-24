// Room events carry explicit chat, locations, and media signaling.
const AGENT_TRACK = "repo-city-agent-voice";

export function createReviewParty(options = {}) {
  const Peer = options.RTCPeerConnection ?? globalThis.RTCPeerConnection;
  const Stream = options.MediaStream ?? globalThis.MediaStream;
  const capture = options.getUserMedia ?? (constraints => navigator.mediaDevices.getUserMedia(constraints));
  const listeners = new Set(), peers = new Map(), remoteStreams = new Map(), routes = new Map(), muted = new Set();
  const agentMuted = new Set(), agentVolume = new Map();
  let room, member, credentials, generation = 0;
  let transport, meshEvents, reviewReady = false;
  let status = "solo", error = "", comparisonError = "", members = [], cues = [], chat = [], sketch = null, collaboration = null, sequence = 0;
  let microphone, outgoing, captureRequest, leaving = false, speaking = false, liveFocus = false, agentInput = false, shareWithAgents = false;
  let roomMicrophoneMuted = false;
  let currentFocus = null, lastFocus = "", lastPose = 0, agentAdapter = options.agentAdapter;
  const connectedAgent = () => Boolean(agentAdapter?.connected());
  const state = () => ({ room, member, members, cues, chat, sketch, collaboration, status, error: error || comparisonError, reviewReady, voice: Boolean(microphone), speaking,
    roomMicrophoneMuted, liveFocus, agentInput, shareWithAgents, agentConnected: connectedAgent(), muted: [...muted],
    agentMuted: [...agentMuted], agentVolume: Object.fromEntries(agentVolume) });
  const changed = () => { for (const listener of listeners) listener(state()); };
  const send = value => {
    if (meshEvents && status === "connected") {
      const epoch = generation;
      void meshEvents.send(value).catch(problem => {
        if (epoch === generation) { error = problem.message; changed(); }
      });
    }
  };
  function receivePose(id, message) {
    const person = id !== member?.id && members.find(value => value.id === id);
    const prior = person?.pose;
    if (person && person.generation === message.generation && (!prior || (message.pose_seq ?? message.seq) > (prior.pose_seq ?? prior.seq ?? -1))) {
      person.pose = message;
      return true;
    }
    return false;
  }
  function voiceState() {
    send({ type: "voice", enabled: Boolean(microphone), speaking, agent_input: agentInput && connectedAgent(), share_with_agents: shareWithAgents });
  }
  function talk(held) {
    speaking = Boolean(held && outgoing && !roomMicrophoneMuted);
    for (const track of outgoing?.getTracks() ?? []) track.enabled = speaking;
    voiceState(); changed();
  }
  function clearRoutes() { for (const close of routes.values()) close?.(); routes.clear(); }
  function updateAgentRoutes() {
    clearRoutes();
    if (!agentInput || !connectedAgent()) {
      if (agentInput) { agentInput = false; voiceState(); changed(); }
      return;
    }
    if (microphone && shareWithAgents) routes.set(member.id, agentAdapter.attach({ participant: member.id, stream: microphone }));
    for (const [id, stream] of remoteStreams) {
      if (members.find(value => value.id === id)?.voice?.share_with_agents) {
        routes.set(id, agentAdapter.attach({ participant: id, stream }));
      }
    }
  }
  function dropPeer(id) {
    const entry = peers.get(id);
    if (entry) { entry.pc.close(); entry.audio?.remove?.(); entry.agentAudio?.remove?.(); peers.delete(id); }
    remoteStreams.delete(id);
  }
  function updateAgentPlayback(id) {
    const audio = peers.get(id)?.agentAudio;
    if (!audio) return;
    audio.muted = agentMuted.has(id) || !members.some(person => person.id === id && person.voice?.agent_output);
    audio.volume = (agentVolume.get(id) ?? 100) / 100;
  }
  function disableVoice() {
    if (captureRequest) captureRequest.canceled = true;
    for (const stream of [microphone, outgoing]) for (const track of stream?.getTracks() ?? []) track.stop();
    microphone = outgoing = undefined; speaking = false;
    for (const id of [...peers.keys()]) dropPeer(id);
    clearRoutes(); voiceState(); changed();
  }
  const mediaError = problem => { error = `Voice unavailable: ${problem.message ?? problem}`; changed(); };
  const iceConfiguration = () => ({
    iceServers: credentials.ice_servers ?? [], iceTransportPolicy: credentials.ice_transport_policy ?? "all",
  });
  function peer(id) {
    if (peers.has(id)) return peers.get(id);
    const pc = new Peer(iceConfiguration());
    const entry = { pc, pending: [], chain: Promise.resolve() };
    peers.set(id, entry);
    for (const track of outgoing?.getTracks() ?? []) pc.addTrack(track, outgoing);
    pc.addTransceiver?.("audio", { direction: "recvonly" });
    pc.onicecandidate = ({ candidate }) => { if (candidate) send({ type: "signal", to: id, signal: { type: "ice", candidate: candidate.toJSON?.() ?? candidate } }); };
    pc.ontrack = event => {
      const isAgent = event.track.id === AGENT_TRACK || event.streams.some(stream => stream.id === AGENT_TRACK);
      const stream = new Stream([event.track]);
      const audio = options.playRemote ? options.playRemote(id, stream) : Object.assign(document.createElement("audio"), { srcObject: stream, autoplay: true });
      if (isAgent) {
        entry.agentAudio?.remove?.();
        entry.agentAudio = audio;
        updateAgentPlayback(id);
      } else {
        entry.audio?.remove?.();
        entry.audio = audio;
        remoteStreams.set(id, stream);
        audio.muted = muted.has(id);
        updateAgentRoutes();
      }
      audio.play?.().catch(() => { error = "Select Enable voice to allow remote audio playback."; changed(); });
    };
    pc.onconnectionstatechange = () => {
      if (pc.connectionState === "failed") mediaError(new Error("Connection failed. Check the configured TURN relay or re-enable voice."));
    };
    return entry;
  }
  async function offer(id) {
    const { pc } = peer(id);
    await pc.setLocalDescription(await pc.createOffer());
    send({ type: "signal", to: id, signal: { type: "offer", sdp: pc.localDescription.sdp } });
  }
  function syncPeers() {
    const enabled = new Set(members.filter(value => value.id !== member?.id && value.voice?.enabled).map(value => value.id));
    for (const id of [...peers.keys()]) if (!enabled.has(id)) dropPeer(id);
    for (const id of enabled) updateAgentPlayback(id);
    if (microphone) for (const id of enabled) {
      if (!peers.has(id) && String(member.id).localeCompare(String(id)) < 0) void offer(id).catch(mediaError);
    }
    updateAgentRoutes();
  }
  async function signal(from, signal) {
    if (!microphone || !members.some(value => value.id === from && value.voice?.enabled)) return;
    const entry = peer(from);
    entry.chain = entry.chain.then(async () => {
      const { pc } = entry;
      if (signal.type === "ice") {
        if (pc.remoteDescription) await pc.addIceCandidate(signal.candidate);
        else entry.pending.push(signal.candidate);
      } else {
        await pc.setRemoteDescription({ type: signal.type, sdp: signal.sdp });
        for (const candidate of entry.pending.splice(0)) await pc.addIceCandidate(candidate);
        if (signal.type === "offer") {
          await pc.setLocalDescription(await pc.createAnswer());
          send({ type: "signal", to: from, signal: { type: "answer", sdp: pc.localDescription.sdp } });
        }
      }
    }).catch(mediaError);
    await entry.chain;
  }
  function receiveChat(message) {
    if (!chat.some(item => item.seq === message.seq)) {
      chat = [...chat, message].sort((left, right) => left.seq - right.seq).slice(-32);
    }
  }
  function receive(message) {
    if (message.type === "roster") {
      const poses = new Map(members.map(person => [person.id, person]));
      members = message.members;
      for (const person of members) {
        const old = poses.get(person.id);
        const recent = old?.generation === person.generation ? old?.pose : undefined;
        if (recent && (recent.pose_seq ?? recent.seq ?? -1) > (person.pose?.pose_seq ?? person.pose?.seq ?? -1)) person.pose = recent;
      }
      room = message.room ?? room; syncPeers();
      if (!members.some(value => value.id === member.id)) { disconnect("removed", "Room membership ended."); return; }
    } else if (message.type === "pose") {
      receivePose(message.from, message);
    } else if (message.type === "focus" || message.type === "voice") {
      const person = members.find(value => value.id === message.from);
      if (person) person[message.type] = message.type === "focus" ? message.focus : {
        enabled: message.enabled, speaking: message.speaking, agent_input: message.agent_input,
        share_with_agents: message.share_with_agents, agent_output: message.agent_output === true,
      };
      if (message.type === "voice") syncPeers();
    } else if (message.type === "cue") {
      if (message.seq == null || !cues.some(cue => cue.seq === message.seq)) {
        cues = [...cues.slice(-31), { ...message.cue, from: message.from, seq: message.seq }];
      }
    } else if (message.type === "chat") receiveChat(message);
    else if (message.type === "sketch" && (!sketch || message.seq > sketch.seq)) sketch = message;
    else if (message.type === "collaboration") collaboration = message.collaboration;
    else if (message.type === "signal") { void signal(message.from, message.signal).catch(mediaError); return; }
    else if (["closed", "removed", "expired"].includes(message.type)) { disconnect(message.type, message.reason ?? "Room access ended."); return; }
    else if (message.type === "error") error = message.error ?? "Room request rejected.";
    changed();
  }
  function disconnect(next = "solo", message = "") {
    generation++;
    const previous = transport, events = meshEvents;
    transport = meshEvents = undefined;
    disableVoice();
    void Promise.resolve(events?.close()).catch(() => {}).then(() => previous?.close()).catch(() => {});
    reviewReady = false;
    comparisonError = "";
    leaving = false;
    room = member = credentials = undefined;
    roomMicrophoneMuted = false;
    muted.clear(); agentMuted.clear(); agentVolume.clear();
    members = []; cues = []; chat = []; sketch = collaboration = null; status = next; error = message; liveFocus = agentInput = shareWithAgents = false; changed();
  }
  async function enter(input) {
    if (room) await leave();
    const epoch = ++generation;
    status = "connecting"; error = ""; changed();
    try {
      const openRoom = options.openRoom ?? (await import("./review-party-mesh.mjs")).openMeshRoom;
      const connection = await openRoom({ ...input, relay: options.relay, iceServers: options.iceServers, origin: options.origin });
      if (epoch !== generation) { await connection.close(); return state(); }
      transport = connection;
      const { manifest: admission } = connection;
      if (admission.room.comparison) {
        try {
          if (!options.loadComparison) throw new Error("The pinned room comparison could not be loaded.");
          await options.loadComparison(admission.room.comparison);
          if (epoch === generation) reviewReady = true;
        } catch (problem) {
          if (epoch === generation) comparisonError = problem.message;
        }
      }
      if (epoch !== generation) return state();
      credentials = admission; room = admission.room; member = admission.member; members = [member];
      const update = message => { if (epoch === generation) receive(message); };
      const connectionState = message => {
        if (epoch !== generation) return;
        if (message.type === "reconnecting") {
          status = "reconnecting"; disableVoice(); changed();
        } else if (message.type === "connected") {
          status = "connected"; error = ""; lastFocus = ""; changed();
        } else receive(message);
      };
      const events = await transport.openEvents(update, connectionState);
      if (epoch !== generation) { await events.close(); return state(); }
      meshEvents = events;
      status = "connected"; voiceState(); changed();
      return state();
    } catch (problem) {
      if (epoch === generation) disconnect("error", problem.message);
      throw problem;
    }
  }
  async function leave() {
    const epoch = generation;
    leaving = true;
    disableVoice();
    try { await meshEvents?.send({ type: "leave" }); }
    finally { if (epoch === generation) disconnect(); }
  }
  function navigate(anchor) {
    if (!anchor || !reviewReady) return;
    options.navigate?.({ path: anchor.path, face: anchor.face ?? "source", before: anchor.side === "before" || anchor.before === true,
      ...(anchor.line ? { line: anchor.line } : {}), ...(anchor.end_line ? { end_line: anchor.end_line } : {}) });
  }
  return {
    state, subscribe(listener) { listeners.add(listener); listener(state()); return () => listeners.delete(listener); },
    create: comparison => enter({ comparison }), join: invitation => enter({ invitation }),
    leave, invite: () => meshEvents.invite(), revokeInvite: invitation => meshEvents.revoke(invitation),
    remove: member_id => meshEvents.send({ type: "remove", account: member_id }),
    async sendChat(id, text) {
      if (status !== "connected") throw new Error("Connect to the room to send a message.");
      const message = { type: "chat", id, text };
      await meshEvents.send(message);
    },
    async shareSketch(title, source, format) {
      if (status !== "connected") throw new Error("Connect to the room to share a sketch.");
      const message = { type: "sketch", title, source, format };
      await meshEvents.send(message);
    },
    async close() {
      await meshEvents.send({ type: "close" });
      disconnect("closed", "Host closed the room.");
    },
    follow: id => navigate(members.find(value => value.id === id)?.focus), followCue: navigate,
    shareCue() { if (currentFocus) send({ type: "cue", cue: currentFocus }); },
    setLiveFocus(enabled) { liveFocus = enabled; lastFocus = ""; if (!enabled) send({ type: "focus", focus: null }); changed(); },
    update({ pose, focus }, now = Date.now()) {
      if (!room || status !== "connected") return;
      currentFocus = reviewReady && focus ? { ...focus, side: focus.before ? "before" : "after" } : null;
      if (liveFocus && JSON.stringify(currentFocus) !== lastFocus) { lastFocus = JSON.stringify(currentFocus); send({ type: "focus", focus: currentFocus }); }
      if (pose && (!room.comparison || reviewReady) && now - lastPose >= 65) {
        lastPose = now;
        const packet = { type: "pose", ...pose, seq: ++sequence };
        send(packet);
      }
      if (agentInput && !connectedAgent()) updateAgentRoutes();
    },
    async enableVoice() {
      if (!room || status !== "connected" || leaving || microphone || captureRequest) return;
      const request = { canceled: false };
      captureRequest = request;
      try {
        const stream = await capture({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true }, video: false });
        if (request.canceled) { stream.getTracks().forEach(track => track.stop()); return; }
        microphone = stream;
        outgoing = new Stream(stream.getAudioTracks().map(track => { const copy = track.clone(); copy.enabled = false; return copy; }));
        error = ""; voiceState(); syncPeers(); changed();
      } catch (problem) {
        if (!request.canceled) { mediaError(problem); throw problem; }
      } finally { captureRequest = undefined; }
    },
    disableVoice, talk,
    setRoomMicrophoneMuted(enabled) {
      if (!room || roomMicrophoneMuted === Boolean(enabled)) return;
      roomMicrophoneMuted = Boolean(enabled);
      talk(false);
    },
    mute(id, enabled) { if (enabled) muted.add(id); else muted.delete(id); const audio = peers.get(id)?.audio; if (audio) audio.muted = enabled; changed(); },
    setAgentMuted(id, enabled) {
      if (enabled) agentMuted.add(id); else agentMuted.delete(id);
      updateAgentPlayback(id); changed();
    },
    setAgentVolume(id, percent) {
      if (!Number.isFinite(percent)) return;
      agentVolume.set(id, Math.max(0, Math.min(100, percent)));
      updateAgentPlayback(id); changed();
    },
    setShareWithAgents(enabled) { shareWithAgents = Boolean(enabled); voiceState(); updateAgentRoutes(); changed(); },
    setAgentInput(enabled) { agentInput = Boolean(enabled && connectedAgent()); voiceState(); updateAgentRoutes(); changed(); },
    setAgentAdapter(adapter) { agentAdapter = adapter; updateAgentRoutes(); changed(); },
    suspend() { disableVoice(); currentFocus = null; send({ type: "focus", focus: null }); },
    dispose() { disconnect(); listeners.clear(); },
  };
}
