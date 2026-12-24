import { repositoryPath } from "./city-link.mjs";
import { handleGitHub } from "./github-auth.mjs";

export default {
  async fetch(request, env) {
    const path = new URL(request.url);
    if (["GET", "HEAD"].includes(request.method) && repositoryPath(path.pathname)) {
      return env.ASSETS.fetch(new Request(new URL("/", path), request));
    }
    if (path.pathname.startsWith("/github/")) return handleGitHub(request, env);
    if (path.pathname === "/game/repo_city_bg.wasm") {
      path.pathname += ".gz";
      const compressed = await env.ASSETS.fetch(new Request(path, request));
      if (compressed.ok || compressed.status === 304) {
        const headers = new Headers(compressed.headers);
        headers.set("Content-Type", "application/wasm");
        headers.set("Content-Encoding", "gzip");
        return new Response(compressed.body, { status: compressed.status, headers, encodeBody: "manual" });
      }
    }
    return env.ASSETS.fetch(request);
  },
};
