import { retry } from "./expect.mjs";

function locate(steps, operate, arg) {
  const normalize = value => String(value ?? "").replace(/\s+/g, " ").trim();
  const shown = element => element && element.getClientRects().length > 0
    && !["hidden", "collapse"].includes(getComputedStyle(element).visibility);
  const accessible = element => shown(element) && !element.closest('[aria-hidden="true"], [inert]');
  const references = (element, attribute) => normalize(element.getAttribute(attribute)?.split(/\s+/)
    .map(id => document.getElementById(id)?.textContent ?? "").join(" "));
  const labelled = element => references(element, "aria-labelledby") || element.getAttribute("aria-label")
    || normalize(Array.from(element.labels ?? [], label => label.textContent).join(" "));
  const accessibleName = element => labelled(element) || element.getAttribute("alt")
    || (element.matches('button, [role], a, h1, h2, h3, h4, h5, h6, option') ? normalize(element.innerText ?? element.textContent) : "")
    || (element.matches('input[type="button"], input[type="submit"], input[type="reset"]') ? element.value : "")
    || element.getAttribute("title") || "";
  const implicit = {
    BUTTON: "button", DIALOG: "dialog", FORM: "form", FIELDSET: "group", IMG: "img", NAV: "navigation",
    OPTION: "option", OPTGROUP: "group", PROGRESS: "progressbar", SECTION: "region", TEXTAREA: "textbox",
    H1: "heading", H2: "heading", H3: "heading", H4: "heading", H5: "heading", H6: "heading",
  };
  function role(element) {
    const explicit = element.getAttribute("role");
    if (explicit) return explicit.split(/\s+/)[0];
    if (element.tagName === "A" && element.hasAttribute("href")) return "link";
    if (element.tagName === "SELECT") return element.multiple || element.size > 1 ? "listbox" : "combobox";
    if (element.tagName === "INPUT") {
      if (element.hasAttribute("list")) return "combobox";
      return ({ button: "button", checkbox: "checkbox", email: "textbox", number: "spinbutton", radio: "radio",
        range: "slider", reset: "button", search: "searchbox", submit: "button", tel: "textbox", text: "textbox", url: "textbox",
      })[element.type];
    }
    return implicit[element.tagName];
  }
  function matches(value, pattern, exact) {
    if (pattern === undefined) return true;
    if (typeof pattern === "object") return new RegExp(pattern.source, pattern.flags).test(normalize(value));
    const actual = normalize(value), expected = normalize(pattern);
    return exact ? actual === expected : actual.toLowerCase().includes(expected.toLowerCase());
  }

  let nodes = [document];
  for (const { type, selector, name, exact, includeHidden, index } of steps) {
    if (type === "index") {
      const item = nodes.at(index);
      nodes = item ? [item] : [];
    } else if (type === "filter") {
      nodes = nodes.filter(element => matches(element.textContent, name, exact));
    } else {
      const descendants = [...new Set(nodes.flatMap(node => [...node.querySelectorAll(type === "css" ? selector : "*")]))];
      if (type === "role") nodes = descendants.filter(element => (includeHidden || accessible(element)) && role(element) === selector && matches(accessibleName(element), name, exact));
      else if (type === "label") nodes = descendants.filter(element => labelled(element) && matches(labelled(element), name, exact));
      else if (type === "text") {
        const candidates = [...new Set([...nodes.filter(node => node instanceof Element), ...descendants])];
        const found = candidates.filter(element => !element.matches("style, script, head") && matches(element.textContent, name, exact));
        nodes = found.filter(element => !found.some(child => child !== element && element.contains(child)));
      } else nodes = descendants;
    }
  }
  return operate(nodes, arg, { shown, accessibleName, description: element => references(element, "aria-describedby") || element.getAttribute("aria-description") || "" });
}

const serialize = text => text instanceof RegExp ? { source: text.source, flags: text.flags } : text;

export class Locator {
  constructor(page, steps = []) { this.page = page; this.steps = steps; }
  extend(step) { return new Locator(this.page, [...this.steps, step]); }
  locator(selector, { hasText } = {}) {
    const locator = this.extend({ type: "css", selector });
    return hasText === undefined ? locator : locator.filter({ hasText });
  }
  getByRole(role, { name, exact, includeHidden } = {}) {
    return this.extend({ type: "role", selector: role, name: serialize(name), exact, includeHidden });
  }
  getByText(name, { exact } = {}) { return this.extend({ type: "text", name: serialize(name), exact }); }
  getByLabel(name, { exact } = {}) { return this.extend({ type: "label", name: serialize(name), exact }); }
  filter({ hasText }) { return this.extend({ type: "filter", name: serialize(hasText) }); }
  nth(index) { return this.extend({ type: "index", index }); }
  first() { return this.nth(0); }
  last() { return this.nth(-1); }
  async all() { return Array.from({ length: await this.count() }, (_, index) => this.nth(index)); }
  evaluateAll(callback, arg) { return this.run(callback, arg); }
  async evaluate(callback, arg) {
    const operation = `async ([element], arg) => element ? { value: await (${callback})(element, arg) } : null`;
    const result = await retry(() => this.run(operation, arg), { message: `Element not found: ${this.description()}` });
    return result.value;
  }
  run(callback, arg) { return this.page.evaluate(`(${locate})(${JSON.stringify(this.steps)}, (${callback}), ${JSON.stringify(arg)})`); }
  description() { return this.steps.map(step => step.name?.source ?? step.name ?? step.selector ?? step.type).join(" › "); }
  count() { return this.run(nodes => nodes.length); }
  isVisible() { return this.run(([element], _, { shown }) => Boolean(shown(element))); }
  getAttribute(name) { return this.evaluate((element, attribute) => element.getAttribute(attribute), name); }
  textContent() { return this.evaluate(element => element.textContent); }
  inputValue() { return this.evaluate(element => element.value); }
  boundingBox() {
    return this.run(([element], _, { shown }) => shown(element) ? element.getBoundingClientRect().toJSON() : null);
  }
  focus() { return this.evaluate(element => { element.focus(); }); }
  async press(key, options) { await this.focus(); await this.page.keyboard.press(key, options); }
  async click(options = {}) {
    const { x, y } = await this.point(options);
    await this.page.mouse.click(x, y, options);
  }
  async tap(options = {}) {
    const { x, y } = await this.point(options);
    await this.page.touchscreen.tap(x, y);
  }
  point({ timeout = 10_000, position, force } = {}) {
    return retry(() => this.run(([element], options, { shown }) => {
      if (!shown(element) || !options.force && element.matches(":disabled, [aria-disabled=true]")) return null;
      let box = element.getBoundingClientRect();
      if (box.bottom <= 0 || box.right <= 0 || box.top >= innerHeight || box.left >= innerWidth) {
        element.scrollIntoView({ block: "center", inline: "center" });
        box = element.getBoundingClientRect();
      }
      const x = options.position ? box.x + options.position.x : (Math.max(0, box.left) + Math.min(innerWidth, box.right)) / 2;
      const y = options.position ? box.y + options.position.y : (Math.max(0, box.top) + Math.min(innerHeight, box.bottom)) / 2;
      if (!options.force && !element.contains(document.elementFromPoint(x, y))) return null;
      return { x, y };
    }, { position, force }), { timeout, message: `Element is not actionable: ${this.description()}` });
  }
  fill(value) {
    return this.evaluate((element, text) => {
      element.focus();
      if (element.isContentEditable) element.textContent = text;
      else element.value = text;
      element.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, inputType: "insertReplacementText", data: text }));
    }, value);
  }
  selectOption(option) {
    return this.evaluate((element, option) => {
      const item = [...element.options].find(candidate => typeof option === "string" ? candidate.value === option
        : option.value !== undefined ? candidate.value === option.value : candidate.label === option.label);
      if (!item) throw new Error("No matching select option");
      element.value = item.value;
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
      return [item.value];
    }, option);
  }
  dispatchEvent(type, init) {
    return this.evaluate((element, { type, init }) => { element.dispatchEvent(new Event(type, { bubbles: true, ...init })); }, { type, init });
  }
  async screenshot(options = {}) {
    const clip = await retry(() => this.boundingBox(), { message: `No clip for ${this.description()}` });
    await this.page.evaluate(() => new Promise(resolve => requestAnimationFrame(resolve)));
    return this.page.screenshot({ ...options, clip: { x: clip.x, y: clip.y, width: clip.width, height: clip.height } });
  }
  locatorState(key, name) {
    return this.run((nodes, args, { shown, accessibleName, description }) => {
      const element = nodes[0];
      if (!element) return { count: 0, visible: false, attributes: {}, texts: [] };
      return {
        count: nodes.length,
        visible: Boolean(shown(element)),
        checked: Boolean(element.checked || element.getAttribute("aria-checked") === "true"),
        disabled: element.matches(":disabled") || Boolean(element.closest('[aria-disabled="true"]')),
        focused: element === document.activeElement,
        attributes: Object.fromEntries([...element.attributes].map(attr => [attr.name, attr.value])),
        text: element.textContent,
        texts: nodes.map(item => item.textContent),
        value: element.value,
        name: accessibleName(element),
        description: description(element),
        css: args.key === "toHaveCSS" ? getComputedStyle(element).getPropertyValue(args.name) : undefined,
        property: args.key === "toHaveJSProperty" ? element[args.name] : undefined,
      };
    }, { key, name });
  }
}
