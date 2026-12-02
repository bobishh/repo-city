const publishedCatalog = "https://raw.githubusercontent.com/bobishh/repo-city/main/config/connection-grammars.json";
const bundledCatalog = new URL("./connection-grammars.json", import.meta.url);

async function catalog(url, cacheName) {
  const cache = cacheName ? await globalThis.caches?.open(cacheName).catch(() => undefined) : undefined;
  const read = async response => {
    if (!response?.ok) throw new Error("Connection grammar catalog is unavailable");
    const text = await response.text();
    if (text.length > 256 * 1024) throw new Error("Connection grammar catalog is too large");
    const result = JSON.parse(text);
    if (result.schema !== 1 || !Array.isArray(result.profiles)) throw new Error("Invalid connection grammar catalog");
    return [result.profiles, text];
  };
  try {
    const [profiles, text] = await read(await fetch(url, { signal: AbortSignal.timeout(8000) }));
    if (cache) await cache.put(url, new Response(text)).catch(() => {});
    return profiles;
  } catch {
    const response = await cache?.match(url);
    return response ? (await read(response))[0] : [];
  }
}

export function createConnectionSyntax() {
  const cache = new Map(), pending = new Map();
  const profiles = new Map();
  let bundledReady, publishedReady, checkingBundle = false, checkingPublished = false;
  let worker, version = 0, serial = 0, failed = false;
  const unavailable = "!Could not load the Tree-sitter connection parser.";
  function stop() {
    worker?.terminate();
    pending.clear();
    failed = true;
    version++;
  }
  const extension = path => path.split("/").at(-1).match(/\.([^.]+)$/)?.[1].toLowerCase();
  function profile(path) {
    const suffix = extension(path);
    if (!suffix) return null;
    if (!checkingBundle) {
      checkingBundle = true;
      catalog(bundledCatalog).then(loaded => {
        for (const pack of loaded) {
          for (const ext of pack.extensions ?? []) profiles.set(ext, pack);
        }
      }).finally(() => { bundledReady = true; version++; });
    }
    if (!bundledReady) return undefined;
    if (profiles.has(suffix)) return profiles.get(suffix);
    if (!checkingPublished) {
      checkingPublished = true;
      catalog(publishedCatalog, "repo-city-connection-catalog-v1").then(loaded => {
        for (const pack of loaded) {
          for (const ext of pack.extensions ?? []) {
            if (!profiles.has(ext)) profiles.set(ext, pack);
          }
        }
      }).finally(() => { publishedReady = true; version++; });
    }
    return publishedReady ? null : undefined;
  }
  return {
    profile(path) {
      const pack = profile(path);
      return pack === undefined ? "" : JSON.stringify(pack);
    },
    version: () => version,
    read(path, source) {
      if (failed) return unavailable;
      const pack = profile(path);
      if (!pack) return pack === null ? unavailable : "";
      const key = pack.sha256 + "\0" + (pack.query ?? pack.extractor) + "\0" + source;
      if (cache.has(key)) return cache.get(key);
      if (pending.size >= 24) return "";
      try {
        if (!worker) {
          worker = new Worker(new URL("./connection-worker.js", import.meta.url), { type: "module" });
          worker.addEventListener("error", stop);
          worker.onmessage = ({ data: { id, parsed, error } }) => {
            const key = pending.get(id);
            if (key === undefined) return;
            pending.delete(id);
            cache.set(key, error ? unavailable : JSON.stringify(parsed));
            version++;
          };
        }
        if (cache.size >= 128) {
          for (const [old, value] of cache) {
            if (value) { cache.delete(old); break; }
          }
        }
        cache.set(key, "");
        pending.set(++serial, key);
        worker.postMessage({ id: serial, pack, source });
      } catch {
        stop();
        return unavailable;
      }
      return "";
    },
  };
}
