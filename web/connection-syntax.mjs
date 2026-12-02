export function createConnectionSyntax() {
  const cache = new Map(), pending = new Map();
  let worker, version = 0, serial = 0, failed = false;
  const unavailable = "!Could not load the Tree-sitter connection parser.";
  function stop() {
    worker?.terminate();
    pending.clear();
    failed = true;
    version++;
  }
  return {
    version: () => version,
    read(path, source) {
      if (failed) return unavailable;
      const extension = path.split(".").at(-1);
      const language = { rs: "rust", ts: "typescript", tsx: "tsx" }[extension] ?? "javascript";
      const key = language + "\0" + source;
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
        worker.postMessage({ id: serial, language, source });
      } catch {
        stop();
        return unavailable;
      }
      return "";
    },
  };
}
