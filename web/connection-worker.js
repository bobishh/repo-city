import { Parser as TreeParser, Language } from "./connections/tree-sitter.js";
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

self.onmessage = async ({ data: { id, language, source } }) => {
  let parser, tree;
  try {
    await runtime;
    if (!languages.has(language)) {
      languages.set(language, Language.load(new URL(`./connections/tree-sitter-${language}.wasm`, self.location.href).href));
    }
    parser = new TreeParser();
    parser.setLanguage(await languages.get(language));
    tree = parser.parse(source);
    const root = tree.rootNode;
    const parsed = { imports: [], definitions: Object.create(null), partial: root.hasError };
    for (const item of root.namedChildren) {
      if (item.hasError || item.isMissing) continue;
      if (language === "rust") rust(item, parsed);
      else javascript(item, parsed);
    }
    self.postMessage({ id, parsed });
  } catch {
    self.postMessage({ id, error: true });
  } finally {
    tree?.delete();
    parser?.delete();
  }
};
