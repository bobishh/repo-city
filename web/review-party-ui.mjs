import { invitationQr } from "./review-party-mesh.mjs";

const element = (tag, text, attributes = {}) => {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
  return node;
};

// This is a service projection; the existing VibePad adapter renders its pixels.
export function mountReviewParty(root, client, { comparison = () => null, clipboard = text => navigator.clipboard.writeText(text), initialInvitation = "" } = {}) {
  const status = element("p", "", { role: "status", class: "room-status" });
  const pinned = element("p", undefined, { class: "room-pinned" });
  const entry = element("div", undefined, { class: "room-entry" });
  const hostControls = element("div", undefined, { class: "room-create" });
  const joinControls = element("div", undefined, { class: "room-join" });
  const controls = element("div", undefined, { class: "dialog-actions" });
  const inviteControls = element("div", undefined, { class: "room-share" });
  const roster = element("section", undefined, { "aria-label": "Party members" });
  const cues = element("section", undefined, { "aria-label": "Shared locations" });
  const media = element("fieldset"); media.append(element("legend", "Voice"));
  let feedback = "", busy = false, pendingEntry, membersKey = "", cuesKey = "", chatKey = "", roomId, pendingMessage;
  const act = action => async () => {
    if (busy) return;
    busy = true; feedback = ""; render(client.state());
    try { await action(); } catch (problem) { feedback = problem.message; }
    finally { busy = false; render(client.state()); }
  };
  function button(text, action, parent = controls) {
    const node = element("button", text, { type: "button" }); node.addEventListener("click", act(action)); parent.append(node); return node;
  }
  function input(label, parent) {
    const wrapper = element("label", `${label} `), node = element("input", undefined, { "aria-label": label });
    wrapper.append(node); parent.append(wrapper); return node;
  }
  function check(label, action) {
    const node = input(label, media); node.type = "checkbox"; node.addEventListener("change", () => action(node.checked)); return node;
  }
  const enter = (kind, action) => async () => {
    pendingEntry = kind;
    try { await action(); } finally { pendingEntry = undefined; }
  };
  hostControls.append(element("p", "Start a room and share its link or QR code."));
  const create = button("Create room", enter("create", () => client.create()), hostControls);
  const createReview = button("Create room for this comparison", enter("review", () => client.create(comparison())), hostControls);
  const invitation = input("Invitation link", joinControls);
  Object.assign(invitation, { type: "url", placeholder: "Paste a room link", autocomplete: "off", spellcheck: false, value: initialInvitation });
  const join = button("Join room", enter("join", () => client.join(invitation.value.trim())), joinControls);
  invitation.addEventListener("input", () => render(client.state()));
  invitation.addEventListener("keydown", event => {
    if (event.key === "Enter") { event.preventDefault(); join.click(); }
  });
  entry.append(hostControls, joinControls);
  const leave = button("Leave room", () => client.leave());
  const close = button("Close room", () => client.close());
  const chat = element("section", undefined, { "aria-label": "Room chat" });
  chat.append(element("h3", "Room chat"));
  const draft = element("textarea", undefined, { "aria-label": "Room message", maxlength: "4096", rows: "3" });
  chat.append(draft);
  const send = button("Send message", async () => {
    const text = draft.value.trim();
    if (pendingMessage?.text !== text) pendingMessage = { id: crypto.randomUUID(), text };
    const message = pendingMessage;
    await client.sendChat(message.id, text);
    if (draft.value.trim() === message.text) draft.value = "";
    pendingMessage = undefined;
  }, chat);
  const history = element("div", undefined, { "aria-live": "polite" });
  draft.addEventListener("input", () => render(client.state()));
  chat.append(history);
  const sketches = element("section", undefined, { "aria-label": "Room sketches" });
  const sketchStatus = element("p", "Waiting for a room sketch.");
  const publish = element("div");
  const title = input("Sketch title", publish); title.maxLength = 240;
  const format = element("select", undefined, { "aria-label": "Sketch format" });
  format.append(element("option", "Markdown", { value: "markdown" }), element("option", "Mermaid", { value: "mermaid" }));
  const source = element("textarea", undefined, { "aria-label": "Sketch source", maxlength: "16384", rows: "4" });
  publish.append(format, source);
  const shareSketch = button("Share sketch", () => client.shareSketch(title.value.trim(), source.value.trim(), format.value), publish);
  for (const field of [title, source]) field.addEventListener("input", () => render(client.state()));
  sketches.append(element("h3", "Sketches"), sketchStatus, publish);
  inviteControls.append(element("h3", "Invite people"));
  const inviteLink = input("Share invitation", inviteControls); inviteLink.readOnly = true;
  const qr = element("canvas", undefined, { role: "img", "aria-label": "Room invitation QR code" });
  qr.hidden = true;
  async function createInvitation() {
    inviteLink.value = (await client.invite()).invite_url;
    qr.hidden = true;
    feedback = "Anyone with this unused invitation can join once.";
    return inviteLink.value;
  }
  const invite = button("Create invitation", createInvitation, inviteControls);
  const copy = button("Copy invitation", async () => {
    await clipboard(inviteLink.value || await createInvitation());
    feedback = "Invitation copied. Anyone with the unused link can join once.";
  }, inviteControls);
  const showQr = button("Show QR", async () => {
    if (!qr.hidden) { qr.hidden = true; return; }
    const [width, ...cells] = await invitationQr(inviteLink.value || await createInvitation());
    const scale = 4;
    qr.width = qr.height = width * scale;
    qr.style.maxWidth = "100%";
    const context = qr.getContext("2d");
    context.fillStyle = "white"; context.fillRect(0, 0, qr.width, qr.height);
    context.fillStyle = "black";
    cells.forEach((value, index) => {
      if (value === 0) context.fillRect(index % width * scale, Math.floor(index / width) * scale, scale, scale);
    });
    qr.hidden = false;
  }, inviteControls);
  const revoke = button("Revoke invitation", async () => {
    await client.revokeInvite(inviteLink.value);
    inviteLink.value = ""; qr.hidden = true; feedback = "Invitation revoked.";
  }, inviteControls);
  inviteControls.append(qr);
  const focus = check("Share live reading focus", enabled => client.setLiveFocus(enabled));
  const cue = button("Share current lines", () => client.shareCue(), media);
  const voice = button("Enable voice", () => client.enableVoice(), media);
  const stop = button("Disable voice", () => client.disableVoice(), media);
  const selfMute = check("Mute my microphone for this room", enabled => client.setRoomMicrophoneMuted(enabled));
  const talk = element("p", "Microphone muted.", { role: "status" }); media.append(talk);
  const collaboration = element("section", undefined, { "aria-label": "Published room changes" }); collaboration.hidden = true;
  let collaborationState;
  media.append(element("p", "Hold F8 while flying to talk. Release to mute. Leaving the app stops microphone capture."));
  const consent = check("Allow my voice to reach party agents", enabled => client.setShareWithAgents(enabled));
  const agent = check("Send consenting participants to my connected agent", enabled => client.setAgentInput(enabled));
  const agentStatus = element("p", "No connected agent adapter. Human voice remains available."); media.append(agentStatus);
  root.append(status, pinned, entry, inviteControls, chat, media, roster, cues, sketches, collaboration, controls);

  function render(state) {
    const inRoom = Boolean(state.room), host = state.room?.host_id === state.member?.id;
    collaboration.hidden = !state.collaboration;
    if (state.collaboration && JSON.stringify(state.collaboration) !== collaborationState) {
      collaborationState = JSON.stringify(state.collaboration);
      const { branch, accepted, changes } = state.collaboration;
      const { owner, repo } = state.room.comparison;
      collaboration.replaceChildren(element("p", `${branch} · accepted ${accepted.slice(0, 8)} · ${changes.length} published changes pending`));
      for (const change of changes) {
        const path = [owner, repo].map(encodeURIComponent).join("/");
        collaboration.append(element("a", `View ${change.branch} · ${change.tip.slice(0, 8)}`, {
          href: `https://github.com/${path}/compare/${change.base}...${change.tip}`, target: "_blank", rel: "noopener noreferrer",
        }));
      }
    }
    if (!state.collaboration) collaborationState = undefined;
    if (roomId !== state.room?.id) {
      roomId = state.room?.id;
      inviteLink.value = "";
      qr.hidden = true;
      draft.value = "";
      title.value = source.value = "";
      pendingMessage = undefined;
    }
    const current = inRoom ? state.room.comparison : comparison();
    const label = { connected: "Connected", connecting: "Connecting…", reconnecting: "Reconnecting…", solo: "", error: "Room unavailable" }[state.status] ?? "Room ended";
    status.textContent = [label, feedback || state.error].filter(Boolean).join(" · ");
    pinned.textContent = current ? `${current.owner}/${current.repo} · ${current.head_sha.slice(0, 8)}${current.base_sha ? ` against ${current.base_sha.slice(0, 8)}` : ""}` : "";
    pinned.hidden = !current;
    const locked = busy || state.status === "connecting";
    entry.hidden = inRoom;
    create.disabled = locked;
    create.textContent = pendingEntry === "create" ? "Creating room…" : "Create room";
    createReview.hidden = inRoom || !current;
    createReview.disabled = locked;
    createReview.textContent = pendingEntry === "review" ? "Creating review room…" : "Create room for this comparison";
    join.disabled = locked || !invitation.value.trim();
    join.textContent = pendingEntry === "join" ? "Joining room…" : "Join room";
    leave.hidden = !inRoom; leave.disabled = busy;
    close.hidden = !inRoom || !host; close.disabled = busy;
    chat.hidden = !inRoom;
    sketches.hidden = !inRoom;
    publish.hidden = !host;
    shareSketch.disabled = busy || state.status !== "connected" || !title.value.trim() || !source.value.trim();
    sketchStatus.textContent = state.sketch?.title ?? "Waiting for a room sketch.";
    send.disabled = busy || state.status !== "connected" || !draft.value.trim();
    const nextChat = state.chat.map(message => message.seq).join(",");
    if (nextChat !== chatKey) {
      chatKey = nextChat;
      history.replaceChildren(...state.chat.slice().reverse().map(message => {
        const row = element("div");
        row.append(element("p", message.login), element("p", message.text));
        return row;
      }));
    }
    inviteControls.hidden = !inRoom || !host;
    inviteLink.closest("label").hidden = !inviteLink.value;
    invite.disabled = copy.disabled = showQr.disabled = busy;
    revoke.disabled = busy || !inviteLink.value;
    showQr.textContent = qr.hidden ? "Show QR" : "Hide QR";
    media.hidden = !inRoom;
    focus.closest("label").hidden = cue.hidden = !state.reviewReady;
    focus.checked = state.liveFocus; consent.checked = state.shareWithAgents; agent.checked = state.agentInput;
    voice.disabled = busy || state.voice; stop.disabled = !state.voice;
    selfMute.checked = state.roomMicrophoneMuted;
    talk.textContent = state.roomMicrophoneMuted ? "Your room microphone is muted."
      : state.speaking ? "Transmitting to party while F8 is held."
      : state.voice ? "Hold F8 while flying to talk." : "Room voice is off.";
    agent.disabled = !state.agentConnected;
    agentStatus.textContent = state.agentConnected ? "Agent input includes only participants who allow sharing." : "No connected local agent.";
    const nextMembers = JSON.stringify([state.members.map(({ id, login, focus, voice }) => ({ id, login, focus, voice })), state.muted, state.agentMuted, state.agentVolume]);
    if (nextMembers !== membersKey) {
      membersKey = nextMembers; roster.replaceChildren(element("h3", "Members"));
      for (const person of state.members) {
        const row = element("div"), anchor = person.focus;
        const details = [person.login, person.voice?.speaking ? "speaking" : "", person.voice?.agent_input ? "forwarding consenting voices to agent" : "",
          person.voice?.agent_output ? "sharing agent voice with room" : "",
          anchor ? `${anchor.path}${anchor.line ? `:${anchor.line}` : ""} · ${anchor.face} · ${anchor.side}` : "not sharing focus"].filter(Boolean).join(" · ");
        row.append(element("p", details));
        if (person.id !== state.member?.id) {
          const follow = button("Fly to view", () => client.follow(person.id), row); follow.disabled = !anchor || !state.reviewReady;
          const muted = input(`Mute ${person.login}`, row); muted.type = "checkbox";
          muted.checked = state.muted.includes(person.id);
          muted.addEventListener("change", () => client.mute(person.id, muted.checked));
          if (person.voice?.agent_output) {
            const agentMute = input(`Mute agent for ${person.login}`, row);
            agentMute.type = "checkbox";
            agentMute.checked = state.agentMuted.includes(person.id);
            agentMute.addEventListener("change", () => client.setAgentMuted(person.id, agentMute.checked));
            const volume = input(`Agent volume for ${person.login}`, row);
            volume.type = "range"; volume.min = 0; volume.max = 100;
            volume.value = state.agentVolume[person.id] ?? 100;
            volume.addEventListener("change", () => client.setAgentVolume(person.id, volume.valueAsNumber));
          }
          if (host) button(`Remove ${person.login}`, () => client.remove(person.id), row);
        }
        roster.append(row);
      }
    }
    const nextCues = JSON.stringify(state.cues);
    if (nextCues !== cuesKey) {
      cuesKey = nextCues; cues.replaceChildren(element("h3", "Shared locations"));
      for (const anchor of state.cues) button(`${state.members.find(person => person.id === anchor.from)?.login ?? "Member"}: ${anchor.path}:${anchor.line ?? 1}`, () => client.followCue(anchor), cues);
    }
    roster.hidden = !inRoom;
    cues.hidden = !state.reviewReady;
  }
  const unsubscribe = client.subscribe(render);
  return { refresh: () => render(client.state()), dispose: unsubscribe };
}
