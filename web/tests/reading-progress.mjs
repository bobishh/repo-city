// Count saved source rows, including overlapping visits, without relying on picker UI.
export function revealedLines(page) {
  return page.evaluate(async () => {
    const { readProgress } = await import("/progress.mjs");
    const lines = new Set();
    for (const entry of await readProgress(globalThis.repoCity.progressScope())) {
      const { reveal, read_document } = JSON.parse(entry);
      const range = reveal ?? read_document;
      if (!range) continue;
      const key = JSON.stringify([range.path, range.before]);
      for (let row = range.start ?? 0; row < (range.end ?? range.rows); row++) lines.add(key + row);
    }
    return lines.size;
  });
}
