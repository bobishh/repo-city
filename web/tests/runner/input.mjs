import { sleep } from "./expect.mjs";

const special = {
  Alt: ["AltLeft", 18], Control: ["ControlLeft", 17], Shift: ["ShiftLeft", 16], Meta: ["MetaLeft", 91],
  ArrowLeft: ["ArrowLeft", 37], ArrowUp: ["ArrowUp", 38], ArrowRight: ["ArrowRight", 39], ArrowDown: ["ArrowDown", 40],
  Home: ["Home", 36], End: ["End", 35], PageDown: ["PageDown", 34], PageUp: ["PageUp", 33],
  Backspace: ["Backspace", 8], Tab: ["Tab", 9], Enter: ["Enter", 13, "\r"], Escape: ["Escape", 27], Delete: ["Delete", 46],
  Space: ["Space", 32, " "], Slash: ["Slash", 191, "/"], Equal: ["Equal", 187, "="], Minus: ["Minus", 189, "-"],
  Period: ["Period", 190, "."], Comma: ["Comma", 188, ","], Semicolon: ["Semicolon", 186, ";"],
  Quote: ["Quote", 222, "'"], Backquote: ["Backquote", 192, "`"], Backslash: ["Backslash", 220, "\\"],
  BracketLeft: ["BracketLeft", 219, "["], BracketRight: ["BracketRight", 221, "]"],
};
const shifted = { Slash: "?", Equal: "+", Minus: "_", Period: ">", Comma: "<", Semicolon: ":",
  Quote: '"', Backquote: "~", Backslash: "|", BracketLeft: "{", BracketRight: "}" };
const shiftedDigits = ")!@#$%^&*(";
const modifier = { Alt: 1, Control: 2, Meta: 4, Shift: 8 };
const clickButton = { left: 1, right: 2, middle: 4 };

function keyDefinition(name, shift) {
  if (name in special) {
    const [code, keyCode, base] = special[name];
    const text = shift && shifted[name] || base;
    return { code, key: text && name !== "Enter" ? text : name, windowsVirtualKeyCode: keyCode, text };
  }
  if (/^F(?:[1-9]|1[0-2])$/.test(name)) return { code: name, key: name, windowsVirtualKeyCode: 111 + Number(name.slice(1)) };
  if (/^(?:Key)?[A-Za-z]$/.test(name)) {
    const letter = name.slice(-1), upper = letter.toUpperCase();
    const text = shift || name.length === 1 && letter === upper ? upper : letter.toLowerCase();
    return { code: `Key${upper}`, key: text, windowsVirtualKeyCode: upper.charCodeAt(0), text };
  }
  if (/^(?:Digit)?[0-9]$/.test(name)) {
    const digit = name.slice(-1), text = shift ? shiftedDigits[Number(digit)] : digit;
    return { code: `Digit${digit}`, key: text, windowsVirtualKeyCode: digit.charCodeAt(0), text };
  }
  const punctuation = Object.values(special).find(([, , text]) => text === name);
  if (punctuation) return keyDefinition(punctuation[0], shift);
  if (name.length === 1) return { code: "", key: name, windowsVirtualKeyCode: name.charCodeAt(0), text: name };
  throw new Error(`Unsupported key ${name}`);
}

export class Input {
  constructor(page) {
    this.page = page;
    this.modifiers = 0;
    this.x = 0;
    this.y = 0;
    this.buttons = 0;
    this.keyboard = {
      press: (key, options) => this.press(key, options),
      type: (text, options) => this.type(text, options),
    };
    this.mouse = {
      move: (x, y, options) => this.move(x, y, options),
      down: options => this.mouseEvent("mousePressed", options),
      up: options => this.mouseEvent("mouseReleased", options),
      click: (x, y, options) => this.click(x, y, options),
      dblclick: (x, y, options) => this.click(x, y, { ...options, clickCount: 2 }),
      wheel: (deltaX, deltaY) => this.dispatchMouse("mouseWheel", { deltaX, deltaY }),
    };
    this.touchscreen = { tap: (x, y) => this.tap(x, y) };
  }

  async dispatchKey(name, down) {
    const mask = modifier[name] ?? 0;
    this.modifiers = down ? this.modifiers | mask : this.modifiers & ~mask;
    const { text, ...key } = keyDefinition(name, this.modifiers & modifier.Shift);
    const insert = down && !(this.modifiers & (modifier.Alt | modifier.Control | modifier.Meta)) ? text : undefined;
    await this.page.send("Input.dispatchKeyEvent", { ...key, modifiers: this.modifiers,
      type: down ? (insert ? "keyDown" : "rawKeyDown") : "keyUp", text: insert, unmodifiedText: insert,
    });
  }
  async press(combo, { delay = 0 } = {}) {
    const keys = combo.split("+").map(name => name === "ControlOrMeta"
      ? (/Mac/.test(navigator.platform) ? "Meta" : "Control") : name);
    const key = keys.pop();
    for (const held of keys) await this.dispatchKey(held, true);
    try {
      await this.dispatchKey(key, true);
      if (delay) await sleep(delay);
      await this.dispatchKey(key, false);
    } finally {
      for (const held of keys.reverse()) await this.dispatchKey(held, false);
    }
  }
  async type(characters, { delay = 0 } = {}) {
    for (const character of characters) {
      if (character === "\n") await this.press("Enter", { delay });
      else if (/^[A-Z]$/.test(character)) await this.press(`Shift+Key${character}`, { delay });
      else if (shiftedDigits.includes(character)) await this.press(`Shift+Digit${shiftedDigits.indexOf(character)}`, { delay });
      else if (Object.values(shifted).includes(character)) {
        const [key] = Object.entries(shifted).find(([, text]) => text === character);
        await this.press(`Shift+${key}`, { delay });
      } else if (/^[\x20-\x7E]$/.test(character)) await this.press(character, { delay });
      else {
        await this.page.send("Input.insertText", { text: character });
        if (delay) await sleep(delay);
      }
    }
  }

  dispatchMouse(type, details) {
    return this.page.send("Input.dispatchMouseEvent", {
      type, x: this.x, y: this.y, buttons: this.buttons, modifiers: this.modifiers, ...details,
    });
  }
  async move(x, y, { steps = 1 } = {}) {
    const fromX = this.x, fromY = this.y;
    for (let step = 1; step <= steps; step++) {
      this.x = fromX + (x - fromX) * step / steps;
      this.y = fromY + (y - fromY) * step / steps;
      await this.dispatchMouse("mouseMoved", { button: "none" });
    }
  }
  mouseEvent(type, { button = "left", clickCount = 1 } = {}) {
    if (type === "mousePressed") this.buttons |= clickButton[button];
    else this.buttons &= ~clickButton[button];
    return this.dispatchMouse(type, { button, clickCount });
  }
  async click(x, y, { button = "left", delay = 0, clickCount = 1 } = {}) {
    await this.move(x, y);
    for (let count = 1; count <= clickCount; count++) {
      await this.mouseEvent("mousePressed", { button, clickCount: count });
      if (delay) await sleep(delay);
      await this.mouseEvent("mouseReleased", { button, clickCount: count });
    }
  }
  async tap(x, y) {
    await this.page.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    await this.page.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  }
}
