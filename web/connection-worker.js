import { Parser as TreeParser, Language, Query } from "./connections/tree-sitter.js";
const runtime = TreeParser.init({ locateFile: name => new URL(`./connections/${name}`, self.location.href).href });
const languages = new Map();
const declarations = new Set([
  "function_declaration", "generator_function_declaration", "class_declaration",
  "function_item", "struct_item", "enum_item", "type_item", "const_item", "static_item",
  "trait_item", "interface_declaration", "type_alias_declaration", "enum_declaration",
]);

function definition(item, definitions) {
  const names = declarations.has(item.type)
    ? [item.childForFieldName("name")]
    : ["lexical_declaration", "variable_declaration"].includes(item.type)
      ? item.namedChildren.filter(child => child.type === "variable_declarator")
        .map(child => child.childForFieldName("name")).filter(name => name?.type === "identifier")
      : [];
  for (const name of names) {
    if (name) (definitions[name.text] ??= []).push(item.startPosition.row + 1);
  }
}

function specifiers(node, kind, output) {
  if (node.type === kind) output.push(node);
  else for (const child of node.namedChildren) specifiers(child, kind, output);
}

function javascript(item, parsed) {
  const { imports, definitions } = parsed;
  const line = item.startPosition.row + 1, last_line = item.endPosition.row + 1;
  const source = item.childForFieldName("source");
  if (source && ["import_statement", "export_statement"].includes(item.type)) {
    const path = source.text.slice(1, -1);
    if (path.includes("\\")) return;
    const specs = [];
    specifiers(item, item.type === "import_statement" ? "import_specifier" : "export_specifier", specs);
    for (const node of specs) {
      imports.push({ line, last_line, path, symbol: node.childForFieldName("name")?.text, module: false });
    }
    const clause = item.namedChildren.find(child => child.type === "import_clause");
    const defaultImport = clause?.namedChildren.some(child => child.type === "identifier");
    if (defaultImport || !specs.length) {
      imports.push({ line, last_line, path, symbol: defaultImport ? "default" : null, module: false });
    }
  }
  if (item.type === "export_statement") {
    for (const child of item.namedChildren) definition(child, definitions);
    if (item.text.trimStart().startsWith("export default ")) (definitions.default ??= []).push(line);
  }
}

function rustUse(node, prefix, paths) {
  switch (node.type) {
    case "use_list":
      for (const child of node.namedChildren) rustUse(child, prefix, paths);
      break;
    case "scoped_use_list": {
      const module = node.childForFieldName("path");
      const list = node.childForFieldName("list");
      if (list) rustUse(list, module ? prefix + module.text + "::" : prefix, paths);
      break;
    }
    case "use_as_clause": {
      const path = node.childForFieldName("path");
      if (path) rustUse(path, prefix, paths);
      break;
    }
    default: paths.push(prefix + node.text);
  }
}

function rust(item, parsed) {
  definition(item, parsed.definitions);
  const line = item.startPosition.row + 1, last_line = item.endPosition.row + 1;
  const name = item.childForFieldName("name");
  if (item.type === "mod_item" && name && !item.childForFieldName("body")) {
    const previous = item.previousNamedSibling;
    const custom = previous?.type === "attribute_item" && previous.text.includes("path");
    parsed.imports.push({ line, last_line, path: (custom ? "#[path] " : "") + name.text, module: true });
  }
  const argument = item.childForFieldName("argument");
  if (item.type === "use_declaration" && argument) {
    const paths = [];
    rustUse(argument, "", paths);
    for (const path of paths) parsed.imports.push({ line, last_line, path, module: false });
  }
}

async function verifiedBytes(response, sha256) {
  if (!response?.ok) throw new Error("Connection grammar unavailable");
  const bytes = await response.arrayBuffer();
  if (bytes.byteLength > 16 * 1024 * 1024) throw new Error("Connection grammar too large");
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  if ([...digest].map(byte => byte.toString(16).padStart(2, "0")).join("") !== sha256) {
    throw new Error("Connection grammar checksum mismatch");
  }
  return new Uint8Array(bytes);
}

async function loadGrammar(pack) {
  const url = new URL(pack.url);
  if (!["https://cdn.jsdelivr.net", "https://raw.githubusercontent.com"].includes(url.origin)
      || !/^[0-9a-f]{64}$/.test(pack.sha256)) throw new Error("Invalid connection grammar");
  const cache = await globalThis.caches?.open("repo-city-connection-grammars-v1").catch(() => undefined);
  const key = new URL(`./connections/${pack.sha256}.wasm`, self.location.href);
  if (cache) {
    try {
      return await Language.load(await verifiedBytes(await cache.match(key), pack.sha256));
    } catch { /* Fetch and validate the catalogued artifact. */ }
  }
  const offline = /^[a-z0-9.-]+$/.test(pack.bundled ?? "") ? new URL(`./connections/${pack.bundled}`, self.location.href) : null;
  let bytes;
  if (offline) {
    try { bytes = await verifiedBytes(await fetch(offline), pack.sha256); } catch { /* Try the published artifact. */ }
  }
  bytes ??= await verifiedBytes(await fetch(url, { credentials: "omit", signal: AbortSignal.timeout(8000) }), pack.sha256);
  if (cache) await cache.put(key, new Response(bytes)).catch(() => {});
  return Language.load(bytes);
}

self.onmessage = async ({ data: { id, pack, source } }) => {
  let parser, tree, query;
  try {
    await runtime;
    if (!languages.has(pack.sha256)) {
      languages.set(pack.sha256, loadGrammar(pack).catch(error => {
        languages.delete(pack.sha256);
        throw error;
      }));
    }
    const language = await languages.get(pack.sha256);
    parser = new TreeParser();
    parser.setLanguage(language);
    tree = parser.parse(source);
    const root = tree.rootNode;
    const parsed = { imports: [], definitions: Object.create(null), partial: root.hasError };
    if (pack.extractor === "query") {
      query = new Query(language, pack.query);
      parsed.captures = query.matches(root).map(({ captures }) => captures.map(({ name, node }) => ({
        name, text: node.text, line: node.startPosition.row + 1, last_line: node.endPosition.row + 1,
      })));
    } else {
      for (const item of root.namedChildren) {
        if (item.hasError || item.isMissing) continue;
        if (pack.extractor === "rust") rust(item, parsed);
        else javascript(item, parsed);
      }
    }
    self.postMessage({ id, parsed });
  } catch {
    self.postMessage({ id, error: true });
  } finally {
    query?.delete();
    tree?.delete();
    parser?.delete();
  }
};
