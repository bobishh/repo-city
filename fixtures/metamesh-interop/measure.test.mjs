import { assert, sleep, utf8 } from "./browser-checks.mjs";
import { echo, measure, quantile } from "./measure.mjs";

async function detectsMissedSlots() {
  const link = {
    label: "simulated congestion",
    async exchange(data) {
      const bytes = Uint8Array.fromBase64(data);
      if (bytes.length === 32_768 || bytes[0] === 2) await sleep(39);
      return data;
    },
  };
  const opus = Array.from({ length: 100 }, () => Uint8Array.of(1, 2, 3));
  const report = await measure(link, opus, true);
  for (const lane of [report.pose, report.audio]) {
    assert(lane.received > 0);
    assert.equal(lane.received + lane.skipped + lane.failed, lane.scheduled);
  }
  assert(report.audio.skipped > 0);
  assert(report.audio.p95RttMs >= 20);
  assert(report.bulk.completed > 0);
  assert.equal(quantile([], 0.95), null);
}

async function rejectsCorruptedPayloads() {
  const link = { label: "corrupt path", exchange: async () => "" };
  await assert.rejects(echo(link, utf8("pose")), /Corrupt echo/);
}

export async function measureTests() {
  await detectsMissedSlots();
  await rejectsCorruptedPayloads();
}
