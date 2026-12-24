import { test, expect, config } from "./runner/suite.mjs";
import { readFile, Buffer } from "./runner/files.mjs";
import { startNativeFixture } from "./runner/native.mjs";
import { expectOpen, gpuClick, readTablet, servicePanel } from "./gpu-tablet.mjs";

async function modules(page) {
  for (const name of ["review-party-client.mjs", "review-party-mesh.mjs", "review-party-ui.mjs"]) {
    const body = await readFile(new URL(`../${name}`, import.meta.url), "utf8");
    await page.route(`**/${name}`, route => route.fulfill({ contentType: "text/javascript", body }));
  }
}

test("Rooms opens in VibePad and keeps an invitation until the city opens", async ({ page }, info) => {
  await page.addInitScript(() => localStorage.setItem("repo-city-guide-v1", "seen"));
  await page.route("https://api.github.com/**", route => {
    const path = new URL(route.request().url()).pathname;
    return route.fulfill({ json: path === "/repos/owner/rooms" ? { default_branch: "main" }
      : path.includes("/commits/") ? { sha: "b".repeat(40), parents: [] }
      : path.includes("/git/trees/") ? { tree: [{ path: "README.md", type: "blob", mode: "100644", sha: "b".repeat(40), size: 15 }] }
      : { content: Buffer.from("# Rooms fixture").toString("base64"), encoding: "base64" } });
  });
  await page.route("**/review-party-mesh.mjs", route => route.fulfill({
    contentType: "text/javascript",
    body: `
      export async function invitationQr(link) {
        const module = await import("/mesh/room_host.js");
        await module.default();
        return module.invitationQr(link);
      }
      export async function openMeshRoom({comparison, invitation}) {
        if (comparison || !invitation?.endsWith("#room=fixture")) throw Error("Expected invitation.");
        if (!window.retryRoom) { window.retryRoom = true; throw Error("Relay unavailable."); }
        return {
          manifest: {room:{id:"room",host_id:"1"},member:{id:"1",login:"Host"}},
          async close() {},
          async openEvents() {
            return {async send() {}, async invite() { return {invite_url:location.origin + "/#room=fixture"}; }, async close() {}};
          },
        };
      }`,
  }));
  await page.goto("/");
  await expect(page.getByRole("button", { name: "Rooms", exact: true })).toHaveCount(0);
  const link = new URL("/#room=fixture", page.url()).href;
  await page.goto(link);
  await expect(page.getByText("Open a repository to join the room in VibePad.")).toBeVisible();
  await expect(page.locator("#review-dialog")).not.toHaveAttribute("open", "");

  await page.goto("/?repo=owner%2Frooms");
  await expect(page.locator("#start-screen")).toBeHidden({ timeout: 90_000 });
  await expectOpen(page, "Rooms");
  const rooms = servicePanel(page);
  await expect(rooms.locator(".vibepad-tabs button[aria-pressed=true]")).toHaveText("Rooms");
  await expect(rooms.getByLabel("Invitation link")).toHaveValue(link);
  const join = rooms.getByRole("button", { name: "Join room", exact: true, includeHidden: true });
  await gpuClick(page, join);
  await expect(rooms.getByRole("status", { includeHidden: true }).first()).toContainText("Relay unavailable.");
  await gpuClick(page, join);
  await expect(rooms.getByRole("status", { includeHidden: true }).first()).toHaveText("Connected");
  await expect.poll(async () => JSON.stringify((await readTablet(page))?.nodes)).not.toContain("Sketch title");
  await page.screenshot({path: info.outputPath("vibepad-rooms.png")});
  await gpuClick(page, rooms.getByRole("button", { name: "Show QR", exact: true, includeHidden: true }));
  const qr = rooms.getByRole("img", { name: "Room invitation QR code", includeHidden: true });
  await expect(qr).toHaveAttribute("src", /^blob:/);
  const [quietZone, module] = await qr.evaluate(async image => {
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = image.naturalWidth;
    const context = canvas.getContext("2d");
    context.drawImage(image, 0, 0);
    return [Array.from(context.getImageData(0, 0, 1, 1).data), Array.from(context.getImageData(16, 16, 1, 1).data)];
  });
  expect(quietZone).toEqual([222, 249, 239, 255]);
  expect(module).toEqual([16, 36, 44, 255]);
  await expect.poll(async () => JSON.stringify((await readTablet(page))?.nodes))
    .toMatch(/"kind":"image","text":"Room invitation QR code","source":"blob:[^"]+","data":"iVBOR[^"]+","max_image_size":240/);
  await page.screenshot({path: info.outputPath("vibepad-rooms-qr.png")});
  await gpuClick(page, rooms.getByRole("button", { name: "Hide QR", exact: true, includeHidden: true }));
  await gpuClick(page, rooms.getByRole("button", { name: "Room controls", exact: true, includeHidden: true }));
  await expect.poll(async () => JSON.stringify((await readTablet(page))?.nodes)).toContain("Sketch title");
  await gpuClick(page, rooms.getByRole("button", { name: "Back to chat", exact: true, includeHidden: true }));
  await expect.poll(async () => JSON.stringify((await readTablet(page))?.nodes)).toContain("Room message");
});

test("a room does not use an open city with matching commits from another repository or PR", async ({ page }) => {
  const head = "b".repeat(40), base = "a".repeat(40), denied = [];
  await page.addInitScript(() => localStorage.setItem("repo-city-guide-v1", "seen"));
  await page.route("https://api.github.com/**", route => {
    const path = new URL(route.request().url()).pathname;
    if (path.startsWith("/repos/fork/demo/") || path === "/repos/owner/demo/pulls/7") {
      denied.push(path);
      return route.fulfill({ status: 404, json: { message: "Not Found" } });
    }
    return route.fulfill({ json: path.includes("/commits/") ? { sha: head, parents: [{ sha: base }] }
      : path.includes("/git/trees/") ? { tree: [{ path: "demo.rs", type: "blob", mode: "100644", sha: head, size: 2 }] }
      : { encoding: "base64", content: "MQo=" } });
  });
  await page.route("**/app.mjs*", async route => {
    const source = await readFile(new URL("../app.mjs", import.meta.url), "utf8");
    await route.fulfill({ contentType: "text/javascript", body: `${source}\nwindow.fixtureParty = party;\n` });
  });
  await page.route("**/review-party-mesh.mjs", route => route.fulfill({
    contentType: "text/javascript",
    body: `
      export async function invitationQr() {}
      export async function openMeshRoom({ invitation }) {
        const comparison = { owner: "owner", repo: "demo", head_sha: "${head}", base_sha: "${base}" };
        if (invitation === "fork") comparison.owner = "fork";
        if (invitation === "pr") comparison.pr_number = 7;
        return {
          manifest: { room: { id: invitation, host_id: "1", comparison }, member: { id: "1", login: "Host" } },
          async close() {},
          async openEvents(receive) {
            receive({ type: "roster", members: [{ id: "1", login: "Host" }, { id: "2", login: "Peer" }] });
            return { async send() {}, async close() {} };
          },
        };
      }`,
  }));
  await page.goto("/?repo=owner%2Fdemo&ref=main");
  await expect(page.locator("#start-screen")).toBeHidden({ timeout: 90_000 });
  const join = invitation => page.evaluate(async value => {
    const { status, reviewReady, error } = await window.fixtureParty.join(value);
    return { status, reviewReady, error, peers: JSON.parse(repoCity.partyPeers()).map(member => member.login) };
  }, invitation);
  expect(await join("same")).toEqual({ status: "connected", reviewReady: true, error: "", peers: ["Peer"] });
  for (const invitation of ["fork", "pr"]) {
    expect(await join(invitation)).toEqual({ status: "connected", reviewReady: false, error: expect.stringMatching(/could not be loaded/i), peers: [] });
  }
  expect(denied).toEqual([`/repos/fork/demo/commits/${head}`, "/repos/owner/demo/pulls/7"]);
  await expect(page.locator("#city-repository")).toHaveText("owner/demo");
});

test("a relay timeout retains its error while the MetaMesh node is still borrowed", async ({ page }) => {
  await modules(page);
  await page.route("**/mesh/meta_mesh.js", route => route.fulfill({
    contentType: "text/javascript",
    body: `
      export default function initialize() {}
      export const BrowserNode = {
        async start(_key, relays) {
          window.relays = relays;
          window.releaseRelay = undefined;
          return {
            waitForRelayUrl() { return new Promise(resolve => { window.releaseRelay = resolve; }); },
            async close() { window.nodeClosed = true; },
            free() {
              if (!window.relayFinished) throw Error("Node is still borrowed");
              window.nodeFreed = true;
            },
          };
        },
      };`,
  }));
  await page.clock.install();
  await page.goto("/");
  await page.evaluate(async () => {
    const { createRoomEndpoint } = await import("/review-party-mesh.mjs");
    void createRoomEndpoint("https://euc1-1.relay.n0.iroh.link./").catch(error => { window.relayError = error.message; });
  });
  await page.waitForFunction(() => window.releaseRelay);
  await page.clock.fastForward(8001);
  await expect.poll(() => page.evaluate(() => [window.relayError, window.relays, window.nodeClosed, window.nodeFreed === undefined]))
    .toEqual(["MetaMesh room request timed out.", ["https://euc1-1.relay.n0.iroh.link/"], true, true]);
  await page.evaluate(() => { window.relayFinished = true; window.releaseRelay(); });
  await expect.poll(() => page.evaluate(() => window.nodeFreed)).toBe(true);
});

test("party controls create a link and follow only a selected view; denied microphone keeps room connected", async ({ page }) => {
  await modules(page);
  await page.route("**/party-client-fixture", route => route.fulfill({ contentType: "text/html", body: `<!doctype html><html lang="en"><style>
    body { color:#e4f2f2;background:#0a131a;font:16px system-ui;max-width:600px;padding:20px } button,input,fieldset { border-radius:0 } label { display:block } [hidden] { display:none }
  </style><main><h1>Party</h1><section id="party"></section></main><script type="module">
    import {createReviewParty} from '/review-party-client.mjs';
    import {mountReviewParty} from '/review-party-ui.mjs';
    const comparison={owner:'owner',repo:'project',head_sha:'a'.repeat(40),base_sha:'b'.repeat(40),layout_version:1};
    let socket;window.captures=0;window.jumps=[];
    class Socket {readyState=1;bufferedAmount=0;constructor(){socket=this;window.socket=this} send(){} close(){} }
    const client=createReviewParty({async openRoom(){return {manifest:{room:{id:'room',host_id:'1',comparison},member:{id:'1',login:'alice'}},
      async openEvents(receive){const socket=new Socket();socket.onmessage=event=>receive(JSON.parse(event.data));return {async send(value){socket.send(JSON.stringify(value))}, async invite(){return {invite_url:location.origin+'/#room=fixture'}}, async close(){socket.close()}}}, async close(){}}},getUserMedia:async()=>{window.captures++;throw Error('Microphone permission denied')},
      navigate:anchor=>window.jumps.push(anchor),loadComparison:async()=>{}});
    window.client=client;mountReviewParty(document.querySelector('#party'),client,{comparison:()=>comparison,clipboard:async()=>{}});
    window.deliver=message=>socket.onmessage({data:JSON.stringify(message)});
  </script></html>` }));
  await page.goto("/party-client-fixture");
  await page.getByRole("button", { name: "Create room for this comparison", exact: true }).click();
  await expect(page.getByRole("status").first()).toHaveText("Connected");
  expect(await page.evaluate(() => window.captures)).toBe(0);
  await page.getByRole("button", { name: "Create invitation", exact: true }).click();
  await expect(page.getByLabel("Share invitation")).toHaveValue(/#room=fixture/);
  await page.evaluate(() => window.deliver({type:"roster",members:[{id:"1",login:"alice"},{id:"2",login:"bob",focus:{path:"src/lib.rs",face:"blame",side:"before",line:16}}]}));
  expect(await page.evaluate(() => window.jumps)).toEqual([]);
  await page.getByRole("button", { name: "Fly to view", exact: true }).click();
  expect(await page.evaluate(() => window.jumps)).toEqual([{path:"src/lib.rs",face:"blame",before:true,line:16}]);
  await page.getByRole("button", { name: "Enable voice", exact: true }).click();
  await expect(page.getByRole("status").first()).toContainText("Microphone permission denied");
  await expect(page.getByRole("button", { name: "Leave room", exact: true })).toBeEnabled();
  await expect(page.getByLabel("Send consenting participants to my connected agent")).toBeDisabled();
  await page.getByRole("button", { name: "Leave room", exact: true }).click();
  await expect(page.getByRole("status").first()).toBeEmpty();
});

test("two browser members exchange real WebRTC audio while push-to-talk and leave close capture", async ({ page }) => {
  await modules(page);
  await page.goto("/");
  await page.evaluate(async () => {
    const { createReviewParty } = await import("/review-party-client.mjs");
    const comparison = { owner: "owner", repo: "project", head_sha: "a".repeat(40), base_sha: "b".repeat(40), layout_version: 1 };
    const sockets = new Map(), voices = new Map(), connections = [], captures = [];
    const roster = () => [...sockets.keys()].map(id => ({ id, login: `member${id}`, voice: voices.get(id) }));
    const deliver = (id, value) => sockets.get(id)?.onmessage?.({ data: JSON.stringify(value) });
    const broadcast = value => { for (const id of sockets.keys()) deliver(id, value); };
    const make = id => createReviewParty({
      async openRoom() { return { manifest: { room: { id:"room", host_id:"1", comparison }, member: { id, login:`member${id}` }, ice_servers:[] }, async close() {},
      async openEvents(receive) {
        sockets.set(id, { onmessage: event => receive(JSON.parse(event.data)) });
        return {
          async send(message) {
            if (message.type === "voice") { voices.set(id, message); broadcast({ ...message, from: id }); }
            if (message.type === "signal") queueMicrotask(() => deliver(message.to, { ...message, from: id }));
          },
          async close() { sockets.delete(id); },
        };
      } }; },
      RTCPeerConnection: class extends RTCPeerConnection { constructor(configuration) { super(configuration); connections.push(this); } },
      getUserMedia: async () => {
        const audio = new AudioContext(), oscillator = audio.createOscillator(), destination = audio.createMediaStreamDestination();
        oscillator.connect(destination); oscillator.start(); captures.push({ audio, oscillator, stream: destination.stream }); return destination.stream;
      },
      playRemote: () => ({ muted:false, play:async()=>{}, remove(){} }),
    });
    const first = make("1"), second = make("2");
    await first.create(comparison); await second.join("https://example.test/#room=fixture");
    broadcast({ type:"roster", members:roster() });
    await first.enableVoice(); await second.enableVoice(); first.talk(true);
    window.audioParty = { first, second, connections, captures };
  });
  await expect.poll(() => page.evaluate(async () => {
    const stats = await Promise.all(window.audioParty.connections.map(peer => peer.getStats()));
    return stats.flatMap(report => [...report.values()]).some(value => value.type === "inbound-rtp" && value.kind === "audio" && value.bytesReceived > 0);
  }), { timeout: 15_000 }).toBe(true);
  const result = await page.evaluate(async () => {
    const { first, second, connections, captures } = window.audioParty;
    first.talk(false); first.suspend(); await second.leave(); first.dispose();
    const ended = captures.every(({ stream }) => stream.getTracks().every(track => track.readyState === "ended"));
    const closed = connections.every(peer => peer.connectionState === "closed");
    await Promise.all(captures.map(({ audio }) => audio.close()));
    return { ended, closed };
  });
  expect(result).toEqual({ ended: true, closed: true });
});

async function partyPage(browser, origin) {
  const context = await browser.newContext();
  const page = await context.newPage();
  const url = new URL("/tests/fixtures/party-screen.html", origin);
  url.searchParams.set("relay", config.relay);
  await page.goto(url.href);
  return { page, context };
}

test("hosted MetaMesh room works from static pages and a QR invitation is single use", async ({ browser, baseURL }) => {
  test.skip(!config.relay, "Set a loopback MetaMesh relay for the browser room test.");
  const host = await partyPage(browser, baseURL);
  const first = await partyPage(browser, baseURL);
  const second = await partyPage(browser, baseURL);
  const httpRoomRequests = [];
  for (const { page } of [host, first, second]) {
    page.on("request", request => {
      if (/\/(party|github)\//.test(new URL(request.url()).pathname)) httpRoomRequests.push(request.url());
    });
  }
  try {
    await host.page.getByRole("button", { name: "Create room", exact: true }).click();
    await expect(host.page.getByRole("status").first()).toHaveText("Connected", { timeout: 30_000 });
    await host.page.getByRole("button", { name: "Show QR", exact: true }).click();
    await expect(host.page.getByRole("img", { name: "Room invitation QR code" })).toBeVisible();
    const link = await host.page.getByLabel("Share invitation").inputValue();
    expect(new URL(link).hash).toMatch(/^#room=/);
    await Promise.all([first, second].map(async ({ page }) => {
      await page.getByLabel("Invitation link").fill(link);
      await page.getByRole("button", { name: "Join room", exact: true }).click();
    }));
    const statuses = () => Promise.all([first, second].map(({ page }) => page.getByRole("status").first().textContent()));
    await expect.poll(async () => (await statuses()).sort(), { timeout: 30_000 })
      .toEqual(["Connected", "Room unavailable · Invitation is unavailable."]);
    const guest = (await statuses())[0] === "Connected" ? first : second;
    await host.page.getByRole("textbox", { name: "Room message" }).fill("MetaMesh delivers this message.");
    await host.page.getByRole("button", { name: "Send message", exact: true }).click();
    await expect(guest.page.getByText("MetaMesh delivers this message.", { exact: true })).toBeVisible();
    await host.page.evaluate(() => window.party.client.update({ pose: { position: [1, 2, 3], forward: [0, 0, -1] } }, 1000));
    await expect.poll(() => guest.page.evaluate(() => window.party.client.state().members.find(member => member.id !== window.party.client.state().member.id)?.pose?.position)).toEqual([1, 2, 3]);
    for (const { page } of [host, guest]) await page.getByRole("button", { name: "Enable voice" }).click();
    await host.page.evaluate(() => window.party.client.talk(true));
    await expect.poll(() => guest.page.evaluate(async () => {
      const reports = await Promise.all(window.party.peers.map(peer => peer.getStats()));
      return reports.some(report => [...report.values()].some(stat => stat.type === "inbound-rtp" && stat.kind === "audio" && stat.bytesReceived > 0));
    }), { timeout: 20_000 }).toBe(true);
    expect(httpRoomRequests).toEqual([]);
    await host.page.getByRole("button", { name: /^Remove / }).click();
    await expect(guest.page.getByRole("status").first()).toContainText("membership ended");
    expect(await guest.page.evaluate(() => window.party.captureStopped())).toBe(true);
  } finally { await Promise.all([host.context.close(), first.context.close(), second.context.close()]); }
});

for (const browserHosts of [false, true]) {
  test(`${browserHosts ? "Browser" : "Desktop"} hosts a mixed room`, async ({ browser, baseURL }) => {
    test.skip(!config.nativeFixture || !config.relay, "Set the Rust test binary and isolated MetaMesh relay.");
    const { page, context } = await partyPage(browser, baseURL);
    let native;
    try {
      let invitation;
      if (browserHosts) {
        await page.getByRole("button", { name: "Create room", exact: true }).click();
        await expect(page.getByRole("status").first()).toHaveText("Connected", { timeout: 20_000 });
        await page.getByRole("button", { name: "Create invitation", exact: true }).click();
        invitation = await page.getByLabel("Share invitation").inputValue();
      }
      native = await startNativeFixture(invitation);
      if (!browserHosts) {
        const link = await Promise.race([native.invitation(), native.failure]);
        await page.getByLabel("Invitation link").fill(link);
        await page.getByRole("button", { name: "Join room", exact: true }).click();
        await expect(page.getByRole("status").first()).toHaveText("Connected", { timeout: 20_000 });
      }
      await expect(page.getByRole("region", { name: "Party members" })).toContainText("Participant 2");
      await page.getByRole("textbox", { name: "Room message" }).fill("Hello from the browser");
      await page.getByRole("button", { name: "Send message", exact: true }).click();
      await Promise.race([expect(page.getByText("Hello from the desktop", { exact: true })).toBeVisible(), native.failure]);
    } finally {
      if (native) await native.stop();
      await context.close();
    }
  });
}
