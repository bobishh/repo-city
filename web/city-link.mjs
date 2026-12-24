import { parsePullRequest, parseRepository } from "./github.mjs";

// Keep server resources out of the repository namespace.
const reserved = /^\/(?:assets|game|game-gl|mesh|licenses|connections|syntax(?:-chunks|-source|-licenses)?)\/|^\/github\/(?:login|logout|session|callback|blame|api|public|inventory|review)\/?$/;

export function repositoryInput({ pathname, searchParams }) {
  return searchParams.get("pr") || searchParams.get("repo") || repositoryPath(pathname);
}

export function repositoryPath(pathname) {
  if (reserved.test(pathname) || /^\/party\/config(?:\/|$)/.test(pathname)) return "";
  const match = /^\/([\w-]+\/[\w.-]+)(?:\/pull\/([1-9]\d{0,14}))?\/?$/.exec(pathname);
  if (!match || /\/\.{1,2}$/.test(match[1])) return "";
  return match[2] ? `https://github.com/${match[1]}/pull/${match[2]}` : match[1];
}

export function cityURL(origin, input, { ref, base, exact, world, file }) {
  const pull = parsePullRequest(input);
  const url = new URL("/", origin);
  url.pathname = pull ? `/${pull.name}/pull/${pull.number}` : "/" + parseRepository(input);
  const query = url.searchParams;
  if (!repositoryPath(url.pathname)) {
    url.pathname = "/";
    query.set(pull ? "pr" : "repo", input.trim());
  }
  if (!pull && ref?.trim()) query.set("ref", ref.trim());
  if (!pull && base?.trim()) query.set("base", base.trim());
  if (!pull && exact && base?.trim()) query.set("exact", "1");
  if (world && world !== "code-city") query.set("world", world);
  if (file) query.set("file", file);
  return url;
}

export function shareURL(url, file) {
  const params = url.searchParams;
  return cityURL(url.origin, repositoryInput(url), {
    ref: params.get("ref"), base: params.get("base"), exact: params.get("exact") === "1",
    world: params.get("world"), file,
  });
}
