import assert from "node:assert/strict";
import test from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { echo, measure, quantile } from "./measure.mjs";

test("counts missed audio slots when an echo takes longer than one sample interval", async () => {
  const link = {
    label: "simulated congestion",
    async exchange(data) {
      const bytes = Buffer.from(data, "base64");
      if (bytes.length === 32_768 || bytes[0] === 2) await sleep(39);
      return data;
    },
  };
  const opus = Array.from({ length: 100 }, () => Buffer.from([1, 2, 3]));
  const report = await measure(link, opus, true);
  for (const lane of [report.pose, report.audio]) {
    assert(lane.received > 0);
    assert.equal(lane.received + lane.skipped + lane.failed, lane.scheduled);
  }
  assert(report.audio.skipped > 0);
  assert(report.audio.p95RttMs >= 20);
  assert(report.bulk.completed > 0);
  assert.equal(quantile([], 0.95), null);
});

test("rejects corrupted payloads", async () => {
  const link = { label: "corrupt path", exchange: async () => "" };
  await assert.rejects(echo(link, Buffer.from("pose")), /Corrupt echo/);
});
