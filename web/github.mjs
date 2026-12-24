const API = "https://api.github.com";

export function parseRepository(input) {
  const match = /^(?:https:\/\/github\.com\/)?([\w.-]+)\/([\w.-]+?)(?:\.git)?\/?$/i.exec(input.trim());
  if (!match || match.slice(1).some(part => part === "." || part === "..")) {
    throw new Error("Enter owner/repository or a GitHub repository or pull request URL.");
  }
  return match.slice(1).join("/");
}

export function parsePullRequest(input) {
  if (typeof input !== "string") return null;
  const match = /^https:\/\/github\.com\/([\w.-]+)\/([\w.-]+)\/pull\/([1-9]\d{0,14})(?:\/(?:files|commits|checks))?\/?(?:[?#].*)?$/i.exec(input.trim());
  if (!match || [match[1], match[2]].some(part => part === "." || part === "..")) return null;
  return { name: `${match[1]}/${match[2]}`, number: match[3] };
}

const headers = { Accept: "application/vnd.github+json" };
const requestLimited = "GitHub request limit or access restriction. Try again later.";
const gitOid = /^(?:[a-f\d]{40}|[a-f\d]{64})$/i;

async function readGitHub(request, path, publicObject = false) {
  const response = await request(API + path, publicObject ? { headers, publicObject } : { headers });
  if (!response.ok) {
    if (response.status === 403 || response.status === 429) throw new Error(requestLimited);
    if (response.status === 404) throw new Error("Repository, revision, or file not found. Private repositories need GitHub access.");
    throw new Error(`GitHub returned HTTP ${response.status}.`);
  }
  return response;
}

const MiB = 1024 * 1024;
export function blobLimit(path) {
  return !path || /\.(md|markdown|mdown|mkd|png|jpe?g|webp|gif|bmp|ico|tiff?|tga|p[bnpg]m|pam|qoi|dds|hdr|rgbe|svg|mp4|m4v|webm|mov|ogv)$/i.test(path)
    ? 16 * MiB : MiB;
}

// Blobless inventories can omit sizes. Bound the decoded HTTP stream too.
function bounded(response, max, tooLarge) {
  let received = 0;
  return new Response(response.body.pipeThrough(new TransformStream({
    transform(chunk, controller) {
      received += chunk.byteLength;
      if (received > max) throw tooLarge;
      controller.enqueue(chunk);
    },
  })));
}

async function readRawBlob(request, target, path, sha, limit, tooLarge) {
  const file = path.split("/").map(encodeURIComponent).join("/");
  const url = `https://raw.githubusercontent.com/${target.repository}/${target.sha}/${file}`;
  const response = await request(url, {
    credentials: "omit", redirect: "error", signal: AbortSignal.timeout(12_000),
  }).catch(() => null);
  if (!response) return;
  if (!response.ok) {
    await response.body?.cancel();
    if (response.status === 403 || response.status === 429) throw new Error(requestLimited);
    return;
  }
  const buffer = await bounded(response, limit, tooLarge).arrayBuffer().catch(error => {
    if (error === tooLarge) throw error;
    return null;
  });
  if (!buffer) return;
  const bytes = new Uint8Array(buffer);
  // Raw content may differ from the Git object (for example, Git LFS).
  const header = new TextEncoder().encode(`blob ${bytes.length}\0`);
  const object = new Uint8Array(header.length + bytes.length);
  object.set(header);
  object.set(bytes, header.length);
  const digest = new Uint8Array(await crypto.subtle.digest(sha.length === 40 ? "SHA-1" : "SHA-256", object));
  const id = Array.from(digest, byte => byte.toString(16).padStart(2, "0")).join("");
  if (id === sha.toLowerCase()) return bytes;
}

function commitSuggestion({ sha, commit }) {
  return { ref: sha, label: `${sha.slice(0, 7)} · ${commit.message.split("\n")[0]}` };
}

export async function searchCommits(input, query, request = fetch) {
  const repository = parseRepository(input);
  const words = (query.slice(0, 80).match(/[\p{L}\p{N}_-]+/gu) ?? []).slice(0, 8);
  if (words.join(" ").length < 3) return [];
  const q = `repo:${repository} ${words.map(word => `"${word}"`).join(" ")}`;
  const response = await readGitHub(request, "/search/commits?" + new URLSearchParams({ q, per_page: "8" }));
  const { items } = await response.json();
  return items.filter(item => item.repository?.full_name?.toLowerCase() === repository.toLowerCase())
    .map(commitSuggestion);
}

export async function loadRevisions(input, request = fetch) {
  const path = "/repos/" + parseRepository(input);
  const groups = await Promise.allSettled(["branches?per_page=100", "tags?per_page=50", "commits?per_page=30"]
    .map(async resource => (await readGitHub(request, `${path}/${resource}`)).json()));
  if (groups.every(group => group.status === "rejected")) throw groups[0].reason;
  const [branches, tags, commits] = groups.map(group =>
    group.status === "fulfilled" && Array.isArray(group.value) ? group.value : []);
  return [
    ...branches.map(({ name }) => ({ ref: `refs/heads/${name}`, label: `Branch · ${name}` })),
    ...tags.map(({ name }) => ({ ref: `refs/tags/${name}`, label: `Tag · ${name}` })),
    ...commits.map(commitSuggestion),
  ];
}

function pullState(pull) {
  return pull.merged || pull.merged_at ? "merged" : pull.state;
}

export async function loadPullRequests(input, request = fetch) {
  const repository = parseRepository(input);
  async function list(state) {
    const pulls = [];
    for (let page = 1; page <= 4; page++) {
      const response = await readGitHub(request, `/repos/${repository}/pulls?state=${state}&per_page=50&page=${page}`);
      const batch = await response.json();
      if (!Array.isArray(batch)) throw new Error("Pull requests are unavailable.");
      pulls.push(...batch.filter(pull => Number.isSafeInteger(pull.number) && pull.state === state));
      if (!response.headers.get("Link")?.includes('rel="next"')) break;
    }
    return pulls;
  }
  const groups = await Promise.allSettled([list("open"), list("closed")]);
  if (groups.every(group => group.status === "rejected")) throw groups[0].reason;
  const entries = groups.flatMap(group => group.status === "fulfilled" ? group.value : []);
  return entries.map(pull => ({
    value: `https://github.com/${repository}/pull/${pull.number}`,
    label: `#${pull.number} · ${{ open: "Open", closed: "Closed", merged: "Merged" }[pullState(pull)]} · ${pull.title} · @${pull.user?.login ?? "unknown"} · ${pull.head?.ref ?? "?"} → ${pull.base?.ref ?? "?"}`,
  }));
}

export async function loadLibrary(login, request) {
  async function pages(path, field) {
    const items = [];
    for (let page = 1; page <= 10; page++) {
      const separator = path.includes("?") ? "&" : "?";
      const response = await readGitHub(request, `${path}${separator}per_page=100&page=${page}`);
      const data = await response.json();
      items.push(...(field ? data[field] : data));
      if (!response.headers.get("link")?.includes('rel="next"')) break;
    }
    return items;
  }
  const [mine, stars, installations] = await Promise.allSettled([
    pages(`/users/${encodeURIComponent(login)}/repos?sort=pushed`),
    pages("/user/starred"),
    pages("/user/installations", "installations"),
  ]);
  const installed = await Promise.allSettled((installations.value ?? []).map(({ id }) =>
    pages(`/user/installations/${id}/repositories`, "repositories")));
  const grants = installed.flatMap(result => result.value ?? []);
  const own = [...(mine.value ?? []), ...grants];
  const byName = list => [...new Map(list.map(repo => [repo.full_name, repo])).values()]
    .sort((a, b) => a.full_name.localeCompare(b.full_name));
  return {
    repositories: byName(own.filter(repo => !repo.fork)),
    forks: byName(own.filter(repo => repo.fork)),
    stars: byName(stars.value ?? []),
    partial: [...[mine, stars, installations], ...installed].some(group => group.status === "rejected"),
  };
}

export async function loadGitHub(input, ref, base, request = fetch, {
  exactBase = false, pinnedComparison, onInventory = () => {}, publicInventory,
} = {}) {
  const pull = parsePullRequest(input);
  const name = pull?.name ?? parseRepository(input);
  const visibility = new Map();
  const visibilityChecks = new Map();
  const noteVisibility = (repository, info) => {
    if (typeof info?.private === "boolean") {
      visibility.set(repository.toLowerCase(),
        info.private === false && (info.visibility == null || info.visibility === "public"));
    }
  };
  const read = async (path, repository = name, publicObject = false) =>
    (await readGitHub(request, `/repos/${repository}${path}`, publicObject)).json();
  const isPublic = repository => visibility.get(repository.toLowerCase()) === true;
  const readObject = (path, repository) => read(path, repository, isPublic(repository));
  async function checkVisibility(repository) {
    const key = repository.toLowerCase();
    if (visibility.has(key)) return visibility.get(key);
    if (!visibilityChecks.has(key)) {
      visibilityChecks.set(key, read("", repository).then(info => {
        noteVisibility(repository, info);
        return isPublic(repository);
      }));
    }
    return visibilityChecks.get(key);
  }

  let head, baseline, comparison, comparePath, status = null, headRepository = name, repositorySize;
  async function compare(base, revision) {
    comparePath = `/compare/${encodeURIComponent(base)}...${encodeURIComponent(revision)}`;
    comparison = await read(comparePath);
    return comparison.merge_base_commit;
  }
  if (pull) {
    const details = await read(`/pulls/${pull.number}`);
    status = pullState(details);
    head = details.head;
    if (!head?.sha || !details.base?.sha) throw new Error("Pull request revisions unavailable.");
    if (head.repo?.full_name) headRepository = parseRepository(head.repo.full_name);
    noteVisibility(name, details.base.repo);
    noteVisibility(headRepository, head.repo);
    if (pinnedComparison) {
      headRepository = pinnedComparison.head_owner && pinnedComparison.head_repo
        ? parseRepository(`${pinnedComparison.head_owner}/${pinnedComparison.head_repo}`) : headRepository;
      head = await read(`/commits/${encodeURIComponent(pinnedComparison.head_sha)}`, headRepository);
      baseline = pinnedComparison.base_sha ? await read(`/commits/${encodeURIComponent(pinnedComparison.base_sha)}`) : null;
    } else baseline = await compare(details.base.sha, head.sha);
    if (!baseline?.sha) throw new Error("Pull request merge base unavailable.");
  } else {
    let revision = ref?.trim();
    if (!revision) {
      const info = await read("");
      noteVisibility(name, info);
      repositorySize = info.size;
      revision = info.default_branch;
    }
    if (!revision) throw new Error("This repository has no default branch.");
    head = await read(`/commits/${encodeURIComponent(revision)}`);
    baseline = base?.trim()
      ? (exactBase ? await read(`/commits/${encodeURIComponent(base.trim())}`) : await compare(base.trim(), head.sha))
      : head.parents[0];
  }

  const trees = new Map();
  function subtree(repository, sha, recursive) {
    const key = `${repository.toLowerCase()}:${sha}:${recursive}`;
    if (!trees.has(key)) {
      trees.set(key, readObject(`/git/trees/${sha}${recursive ? "?recursive=1" : ""}`, repository));
    }
    return trees.get(key);
  }

  const before = Object.create(null), after = Object.create(null);
  const counts = { before: 0, after: 0 };
  const roots = [
    { commit: baseline, repository: name, side: "before", files: before },
    { commit: head, repository: headRepository, side: "after", files: after },
  ];
  const folders = roots.filter(root => root.commit).map(({ commit, ...root }) => ({
    ...root, path: "", sha: commit.commit?.tree?.sha ?? commit.sha,
  }));
  async function readPublicInventory(metadata) {
    if (!publicInventory || headRepository !== name) return false;
    if (!await checkVisibility(name)) return false;
    const inventory = await publicInventory(name, head.sha, baseline?.sha ?? null);
    if (inventory.head !== head.sha || inventory.base !== (baseline?.sha ?? null)) {
      throw new Error("Git inventory does not match the requested revisions.");
    }
    const sizes = new Map(metadata.flatMap(tree => (tree.tree ?? [])
      .filter(entry => entry.type === "blob").map(entry => [entry.sha, entry.size])));
    for (const [path, id, mode] of inventory.after) {
      after[path] = { id, mode, size: sizes.get(id) ?? 0 };
    }
    if (inventory.base) {
      Object.assign(before, after);
      for (const path of inventory.absent_from_base) delete before[path];
      for (const [path, id, mode] of inventory.before_changes) {
        before[path] = { id, mode, size: sizes.get(id) ?? 0 };
      }
    }
    onInventory("after", inventory.after.length);
    return true;
  }
  // Large Git histories can consume the anonymous REST quota before the
  // directory walk finishes. Git's blobless transport gets both snapshots in one fetch.
  const largePublicRepo = publicInventory && repositorySize >= 1024 * 1024
    && isPublic(name);
  if (largePublicRepo && await readPublicInventory([])) folders.length = 0;
  for (let offset = 0; offset < folders.length;) {
    const batch = folders.slice(offset, offset + 4);
    // Both sides use one request budget. A truncated branch is split at the
    // next level and each of its children is fetched recursively.
    const complete = await Promise.all(batch.map(folder => subtree(folder.repository, folder.sha, true)));
    if (offset === 0 && complete.some(listing => listing.truncated) && await readPublicInventory(complete)) break;
    const listings = await Promise.all(batch.map((folder, index) => {
      const recursive = complete[index];
      return recursive.truncated
        ? subtree(folder.repository, recursive.sha || folder.sha, false)
        : recursive;
    }));
    listings.forEach((listing, index) => {
      const folder = batch[index];
      if (listing.truncated) throw new Error(`GitHub truncated the directory ${folder.path || "/"}.`);
      for (const entry of listing.tree) {
        const path = folder.path + entry.path;
        if (entry.type === "blob") {
          folder.files[path] = { id: entry.sha, mode: entry.mode, size: entry.size };
          counts[folder.side]++;
        } else if (entry.type === "tree" && complete[index].truncated) {
          folders.push({ ...folder, path: path + "/", sha: entry.sha });
        }
      }
    });
    for (const side of new Set(batch.map(folder => folder.side))) onInventory(side, counts[side]);
    offset += batch.length;
  }
  trees.clear();
  if (!Object.keys(before).length && !Object.keys(after).length) throw new Error("This comparison has no files.");

  const forkBlobs = headRepository === name ? null : new Set(Object.values(after).map(file => file.id));
  function fileTarget(path, useBase) {
    if (!Object.hasOwn(useBase ? before : after, path)) return null;
    return {
      repository: useBase ? name : headRepository,
      sha: useBase ? baseline.sha : head.sha,
    };
  }
  let fileDates;
  function loadChangeDates(paths) {
    if (!fileDates) fileDates = (async () => {
      const remaining = new Set(paths);
      const dates = Object.create(null);
      if (!remaining.size) return dates;
      let commits = comparison?.commits ?? (comparePath ? [] : [head]);
      if (comparePath && comparison?.total_commits > commits.length) {
        commits = [];
        for (let page = 1; commits.length < comparison.total_commits; page++) {
          const batch = (await read(`${comparePath}?per_page=100&page=${page}`)).commits;
          if (!batch?.length) break;
          commits.push(...batch);
        }
      }
      const date = info => Date.parse(info.commit?.committer?.date);
      commits = commits.filter(info => Number.isFinite(date(info))).sort((a, b) => date(b) - date(a));
      for (let offset = 0; remaining.size && offset < commits.length; offset += 4) {
        const batch = await Promise.allSettled(commits.slice(offset, offset + 4).map(async info => {
          if (Array.isArray(info.files) && info.files.length < 300) return info;
          const files = [];
          for (let page = 1;; page++) {
            const query = `/commits/${info.sha}?per_page=100&page=${page}`;
            let details;
            try { details = await read(query, headRepository); }
            catch (error) {
              if (headRepository === name) throw error;
              details = await read(query);
            }
            const entries = details.files ?? [];
            files.push(...entries);
            if (entries.length < 100) break;
          }
          return { ...info, files };
        }));
        let partial = false;
        for (const item of batch) {
          if (item.status === "rejected") {
            partial = true;
            continue;
          }
          const { files } = item.value;
          const time = date(item.value);
          for (const { filename, previous_filename } of files) {
            for (const path of [filename, previous_filename]) {
              if (remaining.delete(path)) dates[path] = time;
            }
          }
        }
        if (partial) break;
      }
      return dates;
    })();
    return fileDates;
  }

  return {
    review: { repository: name, pull: pull?.number ?? null, pullState: status, revision: head.sha, baseline: baseline?.sha ?? null },
    progressScope: JSON.stringify([name.toLowerCase(), head.sha, baseline?.sha ?? null]),
    file(path, useBase) {
      const files = useBase ? before : after;
      return Object.hasOwn(files, path) ? files[path] : undefined;
    },
    loadChangeDates,
    snapshot: JSON.stringify({ name: pull ? `${name}#${pull.number}` : name, revision: head.sha, baseline: baseline?.sha ?? null, before, after }),
    blameURL(path, useBase, line) {
      const target = fileTarget(path, useBase);
      if (!target || !Number.isSafeInteger(line) || line < 1) return null;
      const file = path.split("/").map(encodeURIComponent).join("/");
      return `https://github.com/${target.repository}/blame/${encodeURIComponent(target.sha)}/${file}#L${line}`;
    },
    async blame(path, useBase, lineCount) {
      const target = fileTarget(path, useBase);
      if (!target) return { error: "unavailable" };
      const [owner, repo] = target.repository.split("/");
      const parameters = new URLSearchParams({ owner, repo, sha: target.sha, path });
      const response = await fetch("/github/blame?" + parameters, { signal: AbortSignal.timeout(15_000) });
      if (response.status === 401) return { error: "login" };
      if (!response.ok) return { error: "unavailable" };
      const { ranges } = await response.json();
      const notes = Array(lineCount).fill("");
      for (const { startingLine, endingLine, commit } of ranges) {
        if (!Number.isSafeInteger(startingLine) || !Number.isSafeInteger(endingLine) ||
            startingLine < 1 || endingLine < startingLine || startingLine > lineCount ||
            !commit?.abbreviatedOid || !commit.committedDate) continue;
        const author = commit.author?.name || commit.author?.user?.login || "Unknown author";
        const date = commit.committedDate.slice(0, 16).replace("T", " ");
        notes.fill(`${commit.abbreviatedOid.slice(0, 8)}  ${date}  ${author}`,
          startingLine - 1, Math.min(endingLine, lineCount));
      }
      return notes.some(Boolean) ? { notes } : { error: "unavailable" };
    },
    async blob(sha, path, useBase) {
      const file = typeof useBase === "boolean" ? (useBase ? before : after)[path] : null;
      const target = file?.id === sha ? fileTarget(path, useBase) : null;
      const limit = blobLimit(path);
      const tooLarge = new Error(`File exceeds the ${limit / MiB} MiB limit.`);
      if (target && file.size > limit) throw tooLarge;
      if (target && file.mode !== "120000" && gitOid.test(target.sha) && gitOid.test(sha) &&
          globalThis.crypto?.subtle && await checkVisibility(target.repository).catch(() => false)) {
        const bytes = await readRawBlob(request, target, path, sha, limit, tooLarge);
        if (bytes) return bytes;
      }
      const repository = target?.repository ?? (forkBlobs?.has(sha) ? headRepository : name);
      const response = await readGitHub(request, `/repos/${repository}/git/blobs/${sha}`, isPublic(repository));
      // Allow for base64 expansion, escaped line breaks and the metadata envelope.
      const blob = await bounded(response, limit * 1.5 + 4096, tooLarge).json();
      if (blob.size > limit) throw tooLarge;
      if (blob.encoding !== "base64" || typeof blob.content !== "string") {
        throw new Error("GitHub did not return the file contents.");
      }
      if (Uint8Array.fromBase64) {
        const bytes = Uint8Array.fromBase64(blob.content);
        if (bytes.length > limit) throw tooLarge;
        return bytes;
      }
      const decoded = atob(blob.content);
      if (decoded.length > limit) throw tooLarge;
      const bytes = new Uint8Array(decoded.length);
      for (let index = 0; index < decoded.length; index++) bytes[index] = decoded.charCodeAt(index);
      return bytes;
    },
  };
}

export async function loadCommitHistory(input, revision, page = 1, request = fetch) {
  const repository = parseRepository(input);
  if (!Number.isSafeInteger(page) || page < 1) throw new Error("Invalid history page.");
  const query = new URLSearchParams({ sha: revision, per_page: "100", page: String(page) });
  const rows = await (await readGitHub(request, `/repos/${repository}/commits?${query}`)).json();
  if (!Array.isArray(rows)) throw new Error("GitHub commit history is unavailable.");
  return rows.filter(row => /^[a-f\d]{40,64}$/i.test(row.sha)).map(row => ({
    id: row.sha, summary: String(row.commit?.message ?? "").split("\n")[0],
    author: row.commit?.author?.name ?? "Unknown", date: row.commit?.author?.date ?? "",
  }));
}

export async function loadCommitDetails(input, id, request = fetch) {
  const repository = parseRepository(input);
  if (!/^(?:[a-f\d]{40}|[a-f\d]{64})$/i.test(id)) throw new Error("Invalid commit identifier.");
  let text = "";
  for (let page = 1;; page++) {
    const response = await readGitHub(request, `/repos/${repository}/commits/${id}?per_page=100&page=${page}`);
    const commit = await response.json();
    if (page === 1) text = `${commit.sha}\n${commit.commit?.author?.name ?? ""} · ${commit.commit?.author?.date ?? ""}\n\n${commit.commit?.message ?? ""}\n`;
    for (const file of commit.files ?? []) text += `\n${file.filename}\n${file.patch ?? "Patch unavailable (binary or omitted by GitHub)."}\n`;
    if (text.length > 2 * 1024 * 1024) return text.slice(0, 2 * 1024 * 1024) + "\n[Commit preview truncated.]";
    if (!response.headers.get("Link")?.includes('rel="next"')) return text;
  }
}
