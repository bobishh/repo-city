import { assert, test } from "./unit.mjs";
import { toBase64 } from "./tests/runner/files.mjs";
import { loadGitHub, loadPullRequests, parseRepository, searchCommits } from "./github.mjs";

test("GitHub URLs are normalized to owner and repository", () => {
  assert.equal(parseRepository("https://github.com/owner/project.git"), "owner/project");
  assert.throws(() => parseRepository("https://example.com/owner/project"));
});

test("a branch comparison inventories its merge base and loads source on demand", async () => {
  const seen = [];
  const repo = await loadGitHub("owner/project", "feature/branch", "main", async url => {
    const path = new URL(url).pathname.replace("/repos/owner/project", "");
    seen.push(path);
    if (path.startsWith("/commits/")) return Response.json({ sha: "head", parents: [{ sha: "parent" }] });
    if (path.startsWith("/compare/")) return Response.json({ merge_base_commit: { sha: "base" } });
    if (path.startsWith("/git/trees/")) return Response.json({ tree: [{ path: "src/lib.rs", type: "blob", mode: "100644", sha: path.split("/").at(-1), size: 3 }] });
    return Response.json({ encoding: "base64", content: "eHl6", size: 3 });
  });
  assert.equal(JSON.parse(repo.snapshot).baseline, "base");
  assert.deepEqual(seen, ["/commits/feature%2Fbranch", "/compare/main...head", "/git/trees/base", "/git/trees/head"]);
  assert.equal(new TextDecoder().decode(await repo.blob("head")), "xyz");
});

test("a truncated recursive tree is completed through its subtrees", async () => {
  const files = Array.from({ length: 5001 }, (_, index) => ({
    path: `file-${index}.rs`, sha: `blob-${index}`, type: "blob", mode: "100644", size: 3,
  }));
  const repo = await loadGitHub("owner/project", "main", "", async input => {
    const url = new URL(input);
    if (url.pathname.includes("/commits/")) return Response.json({ sha: "head", parents: [] });
    if (url.searchParams.has("recursive")) return Response.json({ truncated: true, tree: [] });
    if (url.pathname.endsWith("/head")) return Response.json({ tree: [
      { path: "src", sha: "folder", type: "tree" },
      { path: "tests", sha: "folder", type: "tree" },
    ] });
    assert.ok(url.pathname.endsWith("/folder"));
    return Response.json({ tree: files });
  });
  const { after } = JSON.parse(repo.snapshot);
  assert.equal(Object.keys(after).length, 10002);
  assert.equal(after["tests/file-5000.rs"].id, "blob-5000");
});

test("large comparisons share complete recursive subtrees and descend only into truncated branches", async () => {
  const requests = [];
  const entry = (path, sha, type = "tree") => ({ path, sha, type, mode: type === "blob" ? "100644" : "040000", size: 3 });
  const repo = await loadGitHub("owner/large", "main", "", async input => {
    const url = new URL(input);
    if (url.pathname.includes("/commits/")) {
      return Response.json({ sha: "head", commit: { tree: { sha: "head-tree" } }, parents: [{ sha: "base" }] });
    }
    const sha = url.pathname.split("/").at(-1);
    const recursive = url.searchParams.has("recursive");
    requests.push([sha, recursive]);
    if (sha === "head-tree" || sha === "base" || sha === "base-tree") {
      const root = sha === "head-tree" ? "head-tree" : "base-tree";
      if (recursive) return Response.json({ sha: root, truncated: true, tree: [entry("partial.rs", "omit", "blob")] });
      return Response.json({ tree: [entry("src", "shared"), entry("tests", root + "-tests")] });
    }
    if (sha === "shared") {
      assert.equal(recursive, true);
      return Response.json({ tree: [entry("nested", "unneeded"), entry("nested/mod.rs", "stable", "blob")] });
    }
    if (sha.endsWith("-tests")) {
      if (recursive) return Response.json({ sha, truncated: true, tree: [] });
      return Response.json({ tree: [entry("nested", sha + "-nested")] });
    }
    assert.equal(recursive, true);
    return Response.json({ tree: [entry("case.kt", sha, "blob")] });
  });
  const { before, after } = JSON.parse(repo.snapshot);
  assert.deepEqual(Object.keys(after).sort(), ["src/nested/mod.rs", "tests/nested/case.kt"]);
  assert.equal(after["tests/nested/case.kt"].id, "head-tree-tests-nested");
  assert.equal(before["tests/nested/case.kt"].id, "base-tree-tests-nested");
  assert.deepEqual(requests.filter(([sha]) => sha === "shared"), [["shared", true]]);
  assert.equal(requests.some(([sha]) => sha === "unneeded"), false);
});

test("a large public repository loads both commit trees in one blobless inventory", async () => {
  const requests = [];
  const repo = await loadGitHub("owner/huge", "", "", async input => {
    const url = new URL(input);
    requests.push(url.pathname);
    return Response.json(url.pathname.endsWith("/huge")
      ? { default_branch: "main", size: 2_000_000, private: false }
      : { sha: "head", parents: [{ sha: "base" }] });
  }, {
    async publicInventory(repository, head, base) {
      assert.deepEqual([repository, head, base], ["owner/huge", "head", "base"]);
      return {
        head, base, after: [["shared.kt", "common", "100644"], ["new.kt", "added", "100644"]],
        before_changes: [["old.kt", "removed", "100644"]], absent_from_base: ["new.kt"],
      };
    },
  });
  assert.deepEqual(requests, ["/repos/owner/huge", "/repos/owner/huge/commits/main"]);
  const { before, after } = JSON.parse(repo.snapshot);
  assert.equal(before["shared.kt"].id, "common");
  assert.equal(before["old.kt"].id, "removed");
  assert.equal(before["new.kt"], undefined);
  assert.equal(after["new.kt"].id, "added");
  assert.equal(after["old.kt"], undefined);
});

test("public source uses the exact revision and verified raw bytes when GitHub's blob API is rate-limited", async () => {
  const head = "a".repeat(40), base = "b".repeat(40);
  const path = "src/Hello #1.java";
  const versions = { [head]: "class Current {}\n", [base]: "class Before {}\n" };
  const raw = [];
  let rest = 0;
  const repository = await loadGitHub("owner/public", "", "", async (input, options) => {
    const url = new URL(input);
    if (url.hostname === "raw.githubusercontent.com") {
      raw.push(url.pathname);
      assert.equal(options.credentials, "omit");
      const revision = url.pathname.split("/")[3];
      return new Response(versions[revision]);
    }
    if (url.pathname === "/repos/owner/public") return Response.json({ default_branch: "main", private: false });
    if (url.pathname.endsWith("/commits/main")) return Response.json({ sha: head, parents: [{ sha: base }] });
    if (url.pathname.includes("/git/trees/")) return Response.json({ tree: [{
      type: "blob", path, sha: await gitBlobId(versions[url.pathname.split("/").at(-1)]), mode: "100644",
    }] });
    rest++;
    return new Response(null, { status: 429 });
  });
  for (const [revision, before] of [[head, false], [base, true]]) {
    assert.equal(new TextDecoder().decode(await repository.blob(await gitBlobId(versions[revision]), path, before)), versions[revision]);
  }
  assert.deepEqual(raw, [`/owner/public/${head}/src/Hello%20%231.java`, `/owner/public/${base}/src/Hello%20%231.java`]);
  assert.equal(rest, 0);
});

test("wrong raw bytes fall back to the blob API, and a raw rate limit stops", async () => {
  const revision = "a".repeat(40), path = "src/example.js", source = "let value = 2;\n";
  const sha = await gitBlobId(source);
  let status = 200, rest = 0;
  const repository = await loadGitHub("owner/public", "", "", async input => {
    const url = new URL(input);
    if (url.hostname === "raw.githubusercontent.com") return new Response(status === 200 ? "wrong bytes" : null, { status });
    if (url.pathname === "/repos/owner/public") return Response.json({ default_branch: "main", private: false });
    if (url.pathname.endsWith("/commits/main")) return Response.json({ sha: revision, parents: [] });
    if (url.pathname.includes("/git/trees/")) return Response.json({ tree: [{ type: "blob", path, sha, mode: "100644" }] });
    rest++;
    return Response.json({ encoding: "base64", content: toBase64(source) });
  });
  assert.equal(new TextDecoder().decode(await repository.blob(sha, path, false)), source);
  assert.equal(rest, 1);
  status = 429;
  await assert.rejects(repository.blob(sha, path, false), /request limit/);
  assert.equal(rest, 1);
});

test("private revision source stays on the GitHub API", async () => {
  const revision = "a".repeat(40), sha = "b".repeat(40), path = "Secret.java";
  let visibility = 0;
  const repository = await loadGitHub("owner/private", revision, "", async (input, options) => {
    const url = new URL(input);
    assert.equal(url.host, "api.github.com");
    assert.equal(options.publicObject, undefined);
    if (url.pathname === "/repos/owner/private") {
      visibility++;
      return Response.json({ private: true });
    }
    if (url.pathname.includes("/commits/")) return Response.json({ sha: revision, parents: [] });
    if (url.pathname.includes("/git/trees/")) return Response.json({ tree: [{ type: "blob", path, sha, mode: "100644" }] });
    return Response.json({ encoding: "base64", content: toBase64("class Secret {}") });
  });
  const bytes = await Promise.all([repository.blob(sha, path, false), repository.blob(sha, path, false)]);
  assert.equal(visibility, 1);
  assert.equal(new TextDecoder().decode(bytes[0]), "class Secret {}");
});

test("fetches and decodes a GitHub blob larger than one MiB", async () => {
  const source = "# Changelog\n\n" + "A release entry.\n".repeat(75_000) + "Last entry.\n";
  const repo = await loadGitHub("owner/project", "main", "", async url => {
    if (url.includes("/commits/")) return Response.json({ sha: "head", parents: [] });
    if (url.includes("/git/trees/")) return Response.json({ tree: [
      { path: "CHANGELOG.md", sha: "blob", type: "blob", mode: "100644", size: source.length },
    ] });
    return Response.json({ encoding: "base64", size: source.length, content: toBase64(source) });
  });
  assert.equal(new TextDecoder().decode(await repo.blob("blob")), source);
});

test("an individually truncated directory cannot silently drop files", async () => {
  await assert.rejects(loadGitHub("owner/project", "main", "", async url =>
    Response.json(url.includes("/commits/") ? { sha: "head", parents: [] } : { truncated: true })), /truncated/);
});

test("a fork pull request opens the full head, compares from its merge base and reads each side from the right repository", async () => {
  const seen = [];
  const loaded = await loadGitHub("https://github.com/owner/project/pull/17/files#diff", "", "", async url => {
    const path = new URL(url).pathname;
    seen.push(path);
    if (path === "/repos/owner/project/pulls/17") return Response.json({
      state: "open",
      base: { sha: "base-tip" },
      head: { sha: "head-tip", repo: { full_name: "contributor/project" } },
    });
    if (path === "/repos/owner/project/compare/base-tip...head-tip") return Response.json({ merge_base_commit: { sha: "common" } });
    if (path.includes("/git/trees/")) return Response.json({ tree: [
      { path: "src/changed.rs", type: "blob", mode: "100644", sha: path.endsWith("/common") ? "before-blob" : "after-blob", size: 3 },
      { path: "src/unchanged.rs", type: "blob", mode: "100644", sha: "shared-blob", size: 3 },
    ] });
    return Response.json({ encoding: "base64", content: "eHl6", size: 3 });
  });
  const snapshot = JSON.parse(loaded.snapshot);
  assert.equal(snapshot.name, "owner/project#17");
  assert.equal(snapshot.baseline, "common");
  assert.equal(snapshot.after["src/unchanged.rs"].id, "shared-blob");
  assert.equal(loaded.blameURL("src/changed.rs", false, 12),
    "https://github.com/contributor/project/blame/head-tip/src/changed.rs#L12");
  assert.equal(loaded.blameURL("src/changed.rs", true, 9),
    "https://github.com/owner/project/blame/common/src/changed.rs#L9");
  assert.equal(loaded.blameURL("missing.rs", false, 1), null);
  await loaded.blob("before-blob");
  await loaded.blob("after-blob");
  assert.deepEqual(seen, [
    "/repos/owner/project/pulls/17",
    "/repos/owner/project/compare/base-tip...head-tip",
    "/repos/owner/project/git/trees/common",
    "/repos/contributor/project/git/trees/head-tip",
    "/repos/owner/project/git/blobs/before-blob",
    "/repos/contributor/project/git/blobs/after-blob",
  ]);
});

test("closed and merged PRs open the historical head and merge base", async () => {
  for (const merged of [false, true]) {
    const loaded = await loadGitHub("https://github.com/owner/project/pull/17", "", "", async url => {
      const path = new URL(url).pathname;
      if (path.endsWith("/pulls/17")) return Response.json({
        state: "closed", merged, base: { sha: "before" }, head: { sha: "head", repo: null },
      });
      if (path.endsWith("/compare/before...head")) return Response.json({ merge_base_commit: { sha: "base" } });
      return Response.json({ tree: [{
        path: "src/lib.rs", type: "blob", mode: "100644", sha: path.split("/").at(-1), size: 3,
      }] });
    });
    assert.equal(loaded.review.pullState, merged ? "merged" : "closed");
    const snapshot = JSON.parse(loaded.snapshot);
    assert.equal(snapshot.before["src/lib.rs"].id, "base");
    assert.equal(snapshot.after["src/lib.rs"].id, "head");
  }
});

test("a party keeps a fork comparison pinned when the PR head moves", async () => {
  const seen = [];
  const loaded = await loadGitHub("https://github.com/owner/project/pull/17", "", "", async url => {
    const path = new URL(url).pathname; seen.push(path);
    if (path.endsWith("/pulls/17")) return Response.json({ state: "open", base: { sha: "new-base" }, head: { sha: "new-head", repo: { full_name: "contributor/project" } } });
    if (path.endsWith("/commits/pinned-head")) return Response.json({ sha: "pinned-head" });
    if (path.endsWith("/commits/pinned-base")) return Response.json({ sha: "pinned-base" });
    return Response.json({ tree: [{ path: "a.rs", type: "blob", mode: "100644", sha: "blob", size: 1 }] });
  }, { pinnedComparison: { head_sha: "pinned-head", base_sha: "pinned-base", head_owner: "contributor", head_repo: "project" } });
  assert.equal(loaded.review.revision, "pinned-head");
  assert.equal(loaded.review.baseline, "pinned-base");
  assert.ok(seen.includes("/repos/contributor/project/git/trees/pinned-head"));
  assert.ok(!seen.some(path => path.includes("/compare/")));
});

test("the PR picker keeps older open PRs independently of the history limit", async () => {
  const seen = [];
  const entries = await loadPullRequests("owner/project", async url => {
    const { searchParams } = new URL(url);
    const state = searchParams.get("state");
    const page = Number(searchParams.get("page"));
    seen.push([state, page]);
    if (state === "open") return Response.json([{ number: 1, state: "open", title: "Still open" }]);
    assert.equal(state, "closed");
    const closed = Array.from({ length: 50 }, (_, index) => ({
      number: (5 - page) * 50 - index + 1, state: "closed", title: "History",
    }));
    if (page === 1) closed[0].merged_at = "2026-11-16T12:00:00Z";
    return Response.json(closed, { headers: { Link: '<next>; rel="next"' } });
  });
  assert.deepEqual(seen.filter(([state]) => state === "open"), [["open", 1]]);
  assert.deepEqual(seen.filter(([state]) => state === "closed").map(([, page]) => page), [1, 2, 3, 4]);
  assert.equal(entries.length, 201);
  assert.match(entries[0].label, /Open · Still open/);
  assert.match(entries[1].label, /Merged/);
  assert.match(entries[2].label, /Closed/);
  assert.equal(entries[0].value, "https://github.com/owner/project/pull/1");
});

test("revision suggestions preserve qualified names and label commits with subjects", async () => {
  const { loadRevisions } = await import("./github.mjs");
  const fixture = new Map([
    ["branches", [{ name: "feature/flight" }]],
    ["tags", [{ name: "v2" }]],
    ["commits", [{ sha: "a".repeat(40), commit: { message: "Move the city\n\nDetails" } }]],
  ]);
  const items = await loadRevisions("owner/project", async url =>
    Response.json(fixture.get(new URL(url).pathname.split("/").at(-1))));
  assert.deepEqual(items, [
    { ref: "refs/heads/feature/flight", label: "Branch · feature/flight" },
    { ref: "refs/tags/v2", label: "Tag · v2" },
    { ref: "a".repeat(40), label: "aaaaaaa · Move the city" },
  ]);
});

test("commit search uses literal keywords and returns matches from the requested repository", async () => {
  const sha = "a".repeat(40);
  const items = await searchCommits("Owner/Project", 'Tune the motor: "noise"', async url => {
    const target = new URL(url);
    assert.equal(target.pathname, "/search/commits");
    assert.equal(target.searchParams.get("q"), 'repo:Owner/Project "Tune" "the" "motor" "noise"');
    assert.equal(target.searchParams.get("per_page"), "8");
    return Response.json({ items: [
      { sha, commit: { message: "Tune the motor\nDetails" }, repository: { full_name: "owner/project" } },
      { sha: "b".repeat(40), commit: { message: "Tune the motor" }, repository: { full_name: "other/project" } },
    ] });
  });
  assert.deepEqual(items, [{ ref: sha, label: "aaaaaaa · Tune the motor" }]);
});

test("ordinary source stops at one MiB even without inventory sizes", async () => {
  for (const known of [true, false]) {
    let reads = 0;
    const size = 1024 * 1024 + 1;
    const repo = await loadGitHub("owner/project", "main", "", async url => {
      if (url.includes("/commits/")) return Response.json({ sha: "head", parents: [] });
      if (url.includes("/git/trees/")) return Response.json({ tree: [
        { path: "large.rs", sha: "blob", type: "blob", mode: "100644", size: known ? size : 0 },
      ] });
      reads++;
      return Response.json({ encoding: "base64", size, content: "eHl6" });
    });
    await assert.rejects(repo.blob("blob", "large.rs", false), /1 MiB/);
    assert.equal(reads, known ? 0 : 1);
  }
});

async function gitBlobId(source) {
  const encoder = new TextEncoder();
  const header = "blob " + encoder.encode(source).length + "\0";
  const bytes = await crypto.subtle.digest("SHA-1", encoder.encode(header + source));
  return Array.from(new Uint8Array(bytes), byte => byte.toString(16).padStart(2, "0")).join("");
}

test("the viewer selects the shared route only for a known public repository or fork", async () => {
  const sha = "a".repeat(40);
  const seen = [];
  const blobSha = "b".repeat(40);
  const forkBlobSha = "c".repeat(40);
  const request = async (url, options) => {
    const path = new URL(url).pathname;
    if (path.endsWith("/pulls/8")) return Response.json({
      head: { sha, repo: { full_name: "fork/project", private: false, visibility: "public" } },
      base: { sha: blobSha, repo: { full_name: "owner/project", private: true } },
    });
    if (path.includes("/compare/")) return Response.json({ merge_base_commit: { sha: blobSha } });
    seen.push([path, Boolean(options.publicObject)]);
    if (path.includes("/git/trees/")) return Response.json({
      tree: [{ path: "file.rs", type: "blob", mode: "100644", sha: path.includes("/fork/") ? forkBlobSha : blobSha, size: 2 }],
    });
    return Response.json({ encoding: "base64", content: "YQo=", size: 2 });
  };
  const repository = await loadGitHub("https://github.com/owner/project/pull/8", null, null, request);
  await repository.blob(forkBlobSha);
  await repository.blob(blobSha);
  assert.deepEqual(seen, [
    [`/repos/owner/project/git/trees/${blobSha}`, false],
    [`/repos/fork/project/git/trees/${sha}`, true],
    [`/repos/fork/project/git/blobs/${forkBlobSha}`, true],
    [`/repos/owner/project/git/blobs/${blobSha}`, false],
  ]);
});
