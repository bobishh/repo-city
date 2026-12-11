import { createReadStream } from "node:fs";
import { readFile, stat } from "node:fs/promises";
import { Readable } from "node:stream";
import { createServer } from "node:http";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { handleGitHub } from "../web/github-auth.mjs";
import { githubInventory } from "./github-inventory.mjs";

const source = fileURLToPath(new URL("../web/", import.meta.url));
const built = process.env.REPO_CITY_WEB_ROOT || resolve(source, "dist");
const fixture = process.env.REPO_CITY_TEST_PARTY === "1";
const mesh = process.env.REPO_CITY_TEST_MESH_ASSETS;
const origin = process.env.PUBLIC_ORIGIN ?? `http://127.0.0.1:${process.env.PORT ?? 18791}`;
const deployedScript = browserScript(process.env.BROWSER_SCRIPT);
const baseHeaders = { "X-Repo-City-Backend": "vps", "Referrer-Policy": "no-referrer", "X-Content-Type-Options": "nosniff" };
if (process.env.REPO_CITY_REVISION) baseHeaders["X-Repo-City-Revision"] = process.env.REPO_CITY_REVISION;
const types = new Map(Object.entries({
  ".html": "text/html;charset=utf-8", ".mjs": "text/javascript;charset=utf-8", ".js": "text/javascript;charset=utf-8",
  ".css": "text/css;charset=utf-8", ".json": "application/json", ".wasm": "application/wasm", ".svg": "image/svg+xml",
  ".png": "image/png", ".webp": "image/webp", ".woff2": "font/woff2", ".ttf": "font/ttf", ".txt": "text/plain;charset=utf-8",
}));

async function file(root, name) {
  const path = resolve(root, name);
  const child = relative(root, path);
  if (!child || child.startsWith("..") || child.startsWith("/")) return null;
  const info = await stat(path).catch(() => null);
  return info?.isFile() ? { path, size: info.size } : null;
}

function browserScript(configuration) {
  if (!configuration) return "";
  const { src, data = {} } = JSON.parse(configuration);
  if (new URL(src).protocol !== "https:" || !data || Array.isArray(data) || typeof data !== "object") {
    throw Error("BROWSER_SCRIPT requires an HTTPS source and string data attributes.");
  }
  const escape = value => value.replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
  const attributes = Object.entries(data).map(([name, value]) => {
    if (!/^[a-z][a-z0-9]*(?:-[a-z][a-z0-9]*)*$/.test(name) || typeof value !== "string") throw Error("Invalid browser script attribute.");
    return ` data-${name}="${escape(value)}"`;
  });
  return `<script id="deployment-browser-script" defer src="${escape(src)}"${attributes.join("")}></script>`;
}

async function github(request, response, parsed) {
  const input = new Request(new URL(parsed.pathname + parsed.search, origin), {
    method: request.method, headers: request.headers,
    ...(request.method === "GET" || request.method === "HEAD" ? {} : { body: Readable.toWeb(request), duplex: "half" }),
  });
  const result = parsed.pathname.startsWith("/github/inventory/") ? await githubInventory(input)
    : await handleGitHub(input, process.env, (target, options) => fetch(target, { ...options, signal: AbortSignal.timeout(15_000) }));
  for (const [name, value] of result.headers) if (name !== "set-cookie") response.setHeader(name, value);
  const cookies = result.headers.getSetCookie();
  if (cookies.length) response.setHeader("Set-Cookie", cookies);
  response.writeHead(result.status);
  if (result.body && request.method !== "HEAD") Readable.fromWeb(result.body).on("error", () => response.destroy()).pipe(response);
  else response.end();
}

const server = createServer(async (request, response) => {
  try {
    for (const [name, value] of Object.entries(baseHeaders)) response.setHeader(name, value);
    const parsed = new URL(request.url, "http://localhost");
    if (parsed.pathname.startsWith("/github/")) { await github(request, response, parsed); return; }
    if (!["GET", "HEAD"].includes(request.method)) { response.writeHead(405, { Allow: "GET, HEAD" }).end(); return; }
    const name = decodeURIComponent(parsed.pathname.slice(1)) || "index.html";
    if (name === "up") { response.writeHead(200).end(); return; }
    const roots = fixture ? [source, built] : [built];
    let target;
    let encoded = false;
    if (fixture && mesh && name.startsWith("mesh/")) target = await file(mesh, name.slice(5));
    for (const root of roots) {
      if (target) break;
      target = await file(root, name);
      if (!target && name.endsWith(".wasm")) {
        target = await file(root, `${name}.gz`);
        encoded = Boolean(target);
      }
    }
    if (!target) { response.writeHead(404).end(); return; }
    const headers = {
      "Content-Type": types.get(extname(name)) || "application/octet-stream",
      "Content-Length": target.size,
      "Cache-Control": "no-cache",
      "Referrer-Policy": "no-referrer",
      "X-Content-Type-Options": "nosniff",
    };
    if (encoded) headers["Content-Encoding"] = "gzip";
    if (name === "index.html" && deployedScript) {
      const html = (await readFile(target.path, "utf8")).replace("</head>", `${deployedScript}</head>`);
      headers["Content-Length"] = Buffer.byteLength(html);
      response.writeHead(200, headers).end(request.method === "HEAD" ? undefined : html);
      return;
    }
    response.writeHead(200, headers);
    if (request.method === "HEAD") response.end();
    else createReadStream(target.path).on("error", () => response.destroy()).pipe(response);
  } catch {
    if (response.headersSent) response.destroy();
    else response.writeHead(400).end();
  }
});
server.listen(Number(process.env.PORT ?? 18791), process.env.BIND_ADDRESS ?? "127.0.0.1");
