import { test, expect } from "@playwright/test";
import { readFile } from "node:fs/promises";

async function modules(page) {
  for (const name of ["review-party-client.mjs", "review-party-mesh.mjs", "review-party-ui.mjs"]) {
    const body = await readFile(new URL(`../${name}`, import.meta.url), "utf8");
    await page.route(`**/${name}`, route => route.fulfill({ contentType: "text/javascript", body }));
  }
}

test("the mobile Rooms dialog creates a room from the start screen and lets the host retry a failure", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 680 });
  await page.route("**/review-party-mesh.mjs", route => route.fulfill({
    contentType: "text/javascript",
    body: `
      export function invitationQr() {}
      export async function openMeshRoom({comparison, invitation}) {
        if (comparison || invitation) throw Error("Expected an unpinned room.");
        await new Promise((resolve, reject) => {
          window.finishRoomRequest = success => {
            delete window.finishRoomRequest;
            if (success) resolve();
            else reject(Error("Relay unavailable."));
          };
        });
        return {
          manifest: {room:{id:"mobile-room",host_id:"1"},member:{id:"1",login:"Host"}},
          async close() {},
          async openEvents() {
            return {async send() {}, async invite() { return {invite_url:location.origin + "/#room=fixture"}; }, async close() {}};
          },
        };
      }`,
  }));
  await page.goto("/");
  await page.getByRole("button", { name: "Rooms", exact: true }).click();
  const rooms = page.getByRole("dialog", { name: "Rooms" });
  await expect(rooms.getByRole("button", { name: "Close rooms" })).toBeVisible();
  const invitation = rooms.getByLabel("Invitation link");
  await expect(invitation).toBeVisible();
  await expect(rooms.getByRole("button", { name: "Join room", exact: true })).toBeDisabled();
  expect((await invitation.boundingBox()).width).toBeGreaterThan(270);

  const create = rooms.getByRole("button", { name: "Create room", exact: true });
  const status = rooms.getByRole("status").first();
  await create.click();
  await expect(status).toHaveText("Connecting…");
  await expect(rooms.getByRole("button", { name: "Creating room…", exact: true })).toBeDisabled();
  await page.waitForFunction(() => window.finishRoomRequest);
  await page.evaluate(() => window.finishRoomRequest(false));
  await expect(status).toContainText("Relay unavailable.");
  await create.click();
  await expect(status).toHaveText("Connecting…");
  await page.waitForFunction(() => window.finishRoomRequest);
  await page.evaluate(() => window.finishRoomRequest(true));
  await expect(status).toHaveText("Connected");
  await expect(invitation).toBeHidden();
  await rooms.getByRole("button", { name: "Create invitation", exact: true }).click();
  await expect(rooms.getByLabel("Share invitation")).toHaveValue(/#room=fixture$/);
  await rooms.getByRole("button", { name: "Close rooms" }).click();
  await expect(rooms).toBeHidden();
  await page.getByRole("button", { name: "Rooms", exact: true }).click();
  await expect(status).toHaveText("Connected");
  await rooms.getByRole("button", { name: "Leave room", exact: true }).click();
  await rooms.getByRole("button", { name: "Close rooms" }).click();

  const link = new URL("/#room=fixture", page.url()).href;
  await page.goto(link);
  await expect(invitation).toHaveValue(link);
  await expect(rooms.getByRole("button", { name: "Join room", exact: true })).toBeEnabled();
  expect(new URL(page.url()).hash).toBe("");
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
  await expect.poll(() => page.evaluate(() => [window.relayError, window.relays, window.nodeClosed, window.nodeFreed]))
    .toEqual(["MetaMesh room request timed out.", ["https://euc1-1.relay.n0.iroh.link/"], true, undefined]);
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
  url.searchParams.set("relay", process.env.REPO_CITY_TEST_MESH_RELAY);
  await page.goto(url.href);
  return { page, context };
}

test("hosted MetaMesh room works from static pages and a QR invitation is single use", async ({ browser, baseURL }) => {
  test.skip(!process.env.REPO_CITY_TEST_MESH_RELAY, "Set a loopback MetaMesh relay for the browser room test.");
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
    const binary = process.env.REPO_CITY_TEST_NATIVE_BINARY;
    test.skip(!binary || !process.env.REPO_CITY_TEST_MESH_RELAY, "Set the Rust test binary and isolated MetaMesh relay.");
    const { spawn } = await import("node:child_process");
    const { createInterface } = await import("node:readline");
    const { page, context } = await partyPage(browser, baseURL);
    let child, output;
    try {
      let invitation;
      if (browserHosts) {
        await page.getByRole("button", { name: "Create room", exact: true }).click();
        await expect(page.getByRole("status").first()).toHaveText("Connected", { timeout: 20_000 });
        await page.getByRole("button", { name: "Create invitation", exact: true }).click();
        invitation = await page.getByLabel("Share invitation").inputValue();
      }
      child = spawn(binary, ["native_browser_room_fixture", "--ignored", "--nocapture"], {
        env: { ...process.env, REPO_CITY_MESH_RELAY: process.env.REPO_CITY_TEST_MESH_RELAY,
          ...(invitation ? { REPO_CITY_TEST_BROWSER_INVITE: invitation } : {}) },
        stdio: ["pipe", "pipe", "pipe"],
      });
      const failure = new Promise((_, reject) => {
        let stderr = "";
        child.stderr.setEncoding("utf8").on("data", chunk => { stderr += chunk; });
        child.on("error", reject);
        child.on("exit", code => { if (code !== 0) reject(Error(stderr || `Native test exited ${code}`)); });
      });
      void failure.catch(() => {});
      output = createInterface({ input: child.stdout });
      if (!browserHosts) {
        const link = await Promise.race([ (async () => {
          for await (const line of output) if (line.startsWith("https://") && line.includes("#room=")) return line;
          throw Error("No invitation from the desktop host.");
        })(), failure ]);
        await page.getByLabel("Invitation link").fill(link);
        await page.getByRole("button", { name: "Join room", exact: true }).click();
        await expect(page.getByRole("status").first()).toHaveText("Connected", { timeout: 20_000 });
      }
      await expect(page.getByRole("region", { name: "Party members" })).toContainText("Participant 2");
      await page.getByRole("textbox", { name: "Room message" }).fill("Hello from the browser");
      await page.getByRole("button", { name: "Send message", exact: true }).click();
      await Promise.race([expect(page.getByText("Hello from the desktop", { exact: true })).toBeVisible(), failure]);
    } finally {
      if (child) {
        child.stdin.on("error", () => {});
        child.stdin.end("done\n");
        const kill = setTimeout(() => child.kill("SIGTERM"), 3000);
        child.once("exit", () => clearTimeout(kill));
      }
      output?.close();
      await context.close();
    }
  });
}
