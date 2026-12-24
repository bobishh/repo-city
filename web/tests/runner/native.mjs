import { sleep } from "./expect.mjs";

async function request(action, body = {}) {
  const response = await fetch(`/__browser-tests/native/${action}`, { method: "POST", body: JSON.stringify(body) });
  if (!response.ok) throw new Error(await response.text());
  return response.json();
}

export async function startNativeFixture(invitation) {
  await request("start", { invitation });
  let running = true;
  const failure = (async () => {
    while (running) {
      const status = await request("status");
      if (status.error) throw new Error(status.error);
      if (status.finished) break;
      await sleep(100);
    }
    return new Promise(() => {});
  })();
  void failure.catch(() => {});
  return {
    failure,
    async invitation() {
      while (running) {
        const status = await request("status");
        if (status.error) throw new Error(status.error);
        if (status.invitation) return status.invitation;
        if (status.finished) break;
        await sleep(100);
      }
      throw new Error("No invitation from the desktop host.");
    },
    async stop() { running = false; await request("stop"); },
  };
}
