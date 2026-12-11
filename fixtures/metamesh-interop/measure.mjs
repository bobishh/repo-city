import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { setTimeout as sleep } from "node:timers/promises";

const DURATION_MS = 2_000;
const BULK_BYTES = 32_768;
const REALTIME_DEADLINE_MS = 100;

export function quantile(values, fraction) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return Math.round(sorted[Math.ceil(sorted.length * fraction) - 1] * 10) / 10;
}

function packet(kind, sequence, payload) {
  const header = Buffer.alloc(5);
  header.writeUInt8(kind);
  header.writeUInt32BE(sequence, 1);
  return Buffer.concat([header, payload]);
}

export async function echo(link, data) {
  const wire = data.toString("base64");
  assert.equal(await link.exchange(wire), wire, `Corrupt echo over ${link.label}`);
}

// One in flight per lane. Audio discards a slot and pose discards a stale update
// while the reliable stream is busy. The fixture never queues an audio backlog.
async function realtime(link, start, interval, frames, encode) {
  const rtts = [];
  let busy;
  let skipped = 0;
  let failed = 0;
  let onTime = 0;
  let invalidEcho;
  for (let seq = 0; seq < frames; seq++) {
    const scheduled = start + seq * interval;
    await sleep(Math.max(0, scheduled - performance.now()));
    if (busy || performance.now() - scheduled >= interval) {
      skipped++;
      continue;
    }
    const sent = performance.now();
    busy = echo(link, encode(seq)).then(() => {
      const received = performance.now();
      rtts.push(received - sent);
      if (received - scheduled <= REALTIME_DEADLINE_MS) onTime++;
    }, error => {
      if (error instanceof assert.AssertionError) invalidEcho = error;
      failed++;
    }).finally(() => { busy = undefined; });
  }
  await busy;
  if (invalidEcho) throw invalidEcho;
  return {
    scheduled: frames, received: rtts.length, skipped, failed, onTime,
    deadlineMs: REALTIME_DEADLINE_MS, p50RttMs: quantile(rtts, 0.5), p95RttMs: quantile(rtts, 0.95),
  };
}

async function bulk(link, end) {
  const data = randomBytes(BULK_BYTES);
  let completed = 0;
  let failed = 0;
  while (performance.now() < end) {
    try {
      await echo(link, data);
      completed++;
    } catch (error) {
      if (error instanceof assert.AssertionError) throw error;
      failed++;
      break;
    }
  }
  return { completed, failed, bytesPerRequest: BULK_BYTES };
}

export async function measure(link, opus, loaded) {
  assert.equal(opus.length, DURATION_MS / 20);
  const start = performance.now() + 20;
  const [pose, audio, traffic] = await Promise.all([
    realtime(link, start, 50, DURATION_MS / 50, seq => {
      const pose = Buffer.alloc(24);
      pose.writeFloatLE(seq / 10);
      pose.writeFloatLE(-1, 20);
      return packet(1, seq, pose);
    }),
    realtime(link, start, 20, opus.length, seq => packet(2, seq, opus[seq])),
    loaded ? bulk(link, start + DURATION_MS) : null,
  ]);
  return { pose, audio, bulk: traffic };
}
