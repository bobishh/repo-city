import { execFile } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";

const exec = promisify(execFile);
const deadlineMs = 16_000;
const byteLimit = 32 * 1024 * 1024;
const names = /^[\w.-]{1,100}$/;
const revision = /^(?:[a-f\d]{40}|[a-f\d]{64})$/i;
const gitEnvironment = {
  PATH: process.env.PATH,
  LC_ALL: "C",
  GIT_TERMINAL_PROMPT: "0",
  GIT_CONFIG_GLOBAL: "/dev/null",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_ASKPASS: "/bin/false",
  GIT_NO_LAZY_FETCH: "1",
};
let inFlight = 0;

function reply(value, status = 200) {
  return Response.json(value, { status, headers: { "Cache-Control": "no-store" } });
}

export async function githubInventory(request) {
  if (request.method !== "GET") return reply({ error: "Git inventory unavailable." }, 405);
  const url = new URL(request.url);
  const [, owner, repo] = url.pathname.match(/^\/github\/inventory\/([^/]+)\/([^/]+)$/) ?? [];
  const head = url.searchParams.get("head")?.toLowerCase();
  const base = url.searchParams.get("base")?.toLowerCase() ?? null;
  if (!owner || !repo || ![owner, repo].every(name => names.test(name) && ![".", ".."].includes(name))
    || !head || !revision.test(head) || (base !== null && !revision.test(base))) {
    return reply({ error: "Invalid repository or revision." }, 400);
  }
  if (inFlight >= 4) return reply({ error: "Git inventory is busy." }, 503);
  inFlight++;
  let checkout;
  try {
    checkout = await mkdtemp(join(tmpdir(), "repo-city-tree-"));
    const deadline = performance.now() + deadlineMs;
    async function run(args) {
      const remaining = Math.ceil(deadline - performance.now());
      if (remaining <= 0) throw Object.assign(Error("Git inventory timed out."), { killed: true });
      return (await exec("git", args, { cwd: checkout, env: gitEnvironment, timeout: remaining, maxBuffer: byteLimit, signal: request.signal })).stdout;
    }
    await run(["init", "--quiet", "--bare"]);
    await run(["-c", "protocol.version=2", "fetch", "--quiet", "--no-tags", "--no-auto-maintenance", "--filter=blob:none", "--depth=1",
      `https://github.com/${owner}/${repo}.git`, ...new Set([head, base].filter(Boolean))]);
    async function readTree(sha) {
      const result = await run(["ls-tree", "-r", "-z", sha]);
      return result.split("\0").flatMap(row => {
        const match = row.match(/^(\d{6}) blob ([a-f\d]+)\t([\s\S]+)$/);
        return match ? [[match[3], match[2], match[1]]] : [];
      });
    }
    const after = await readTree(head);
    const before = base ? await readTree(base) : [];
    const metadata = tree => new Map(tree.map(([path, oid, mode]) => [path, `${oid} ${mode}`]));
    const afterFiles = metadata(after), beforeFiles = metadata(before);
    const body = JSON.stringify({ head, base, after, before_changes: before.filter(([path, oid, mode]) => afterFiles.get(path) !== `${oid} ${mode}`),
      absent_from_base: base ? after.filter(([path]) => !beforeFiles.has(path)).map(([path]) => path) : [] });
    if (Buffer.byteLength(body) > byteLimit) return reply({ error: "Git inventory is too large." }, 413);
    return new Response(body, { headers: { "Content-Type": "application/json", "Cache-Control": "no-store" } });
  } catch (error) {
    const status = error.killed ? 504 : error.code === "ERR_CHILD_PROCESS_STDIO_MAXBUFFER" ? 413 : 404;
    return reply({ error: "Git inventory unavailable." }, status);
  } finally {
    inFlight--;
    if (checkout) await rm(checkout, { recursive: true, force: true }).catch(() => {});
  }
}
