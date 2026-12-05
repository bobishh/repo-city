// Adapted from Feed the Poor touch.ts at beabe03f5aef648717fa175693cb9a76c953d9d5.
// Repo City adds altitude, independent look, and tablet actions; no pointer lock is required.
// Circular controls follow Feed the Poor style.css at 6b1b2eed8a660bfb9dea2a4259175056d0718e06.
export function createTouchControls({ canvas, document = globalThis.document, browser = globalThis, onPad, enabled = () => true, walking = () => false, diving = () => false } = {}) {
  const panel = document.createElement("nav");
  panel.id = "touch-controls";
  panel.setAttribute("aria-label", "Touch flight controls");
  const icons = {
    Pad: '<rect x="5" y="3" width="14" height="18"/><path d="M10 18h4"/>',
    Map: '<path d="m3 6 6-3 6 3 6-3v15l-6 3-6-3-6 3Zm6-3v15m6-12v15"/>',
    Go: '<path d="m3 10 18-7-7 18-3-8z"/>',
    Read: '<path d="M12 5v16M3 3l9 2 9-2v16l-9 2-9-2z"/>',
    Paint: '<path d="M8 7h8v14H8Zm1-4h6v4m3-4h3M18 6l3 2"/>',
    Notes: '<path d="M4 4h16v12H9l-5 5zM8 8h8m-8 4h5"/>',
    Buoy: '<path d="M12 3v3m-2 0h4l1 10H9zM6 16h12l-2 3H8zM3 21q3-2 6 0t6 0 6 0"/>',
    Up: '<path d="m5 14 7-7 7 7M12 7v14"/>',
    Down: '<path d="m5 10 7 7 7-7M12 3v14"/>',
    Fast: '<path d="m13 2-9 12h7l-1 8L21 9h-8z"/>',
    Use: '<path d="M12 2S4 11 4 15a8 8 0 0 0 16 0c0-4-8-13-8-13ZM8 15c0 2 1 4 4 4"/>',
    Move: '<path d="M12 3v18M3 12h18M8 7l4-4 4 4M8 17l4 4 4-4M7 8l-4 4 4 4m10-8 4 4-4 4"/>',
    Look: '<path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/>',
    Tools: '<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
  };
  const svg = label => `<svg viewBox="0 0 24 24" aria-hidden="true">${icons[label]}</svg>`;
  const button = (label, name, parent = panel) => {
    const element = document.createElement("button");
    element.type = "button"; element.setAttribute("aria-label", name); element.title = name;
    element.innerHTML = svg(label) + `<span class="control-label">${label}</span>`;
    parent.append(element); return element;
  };
  const stick = button("Move", "Move joystick"); stick.id = "move-stick";
  const gazeStick = button("Look", "Look joystick"); gazeStick.id = "look-stick";
  for (const element of [stick, gazeStick]) {
    element.className = "touch-stick";
    element.innerHTML = `<span class="stick-ring"></span><span class="stick-thumb">${svg(element === stick ? "Move" : "Look")}</span>`;
  }
  const tools = document.createElement("div"); tools.className = "touch-actions"; panel.append(tools);
  const utility = document.createElement("div"); utility.className = "touch-utility"; panel.append(utility);
  const route = document.createElement("div");
  route.className = "touch-connection-route";
  route.setAttribute("role", "group");
  route.setAttribute("aria-label", "Connections");
  route.hidden = true;
  panel.append(route);
  const routeStatus = document.createElement("span");
  const routeButton = (text, label, key) => {
    const element = document.createElement("button");
    element.type = "button";
    element.textContent = text;
    element.setAttribute("aria-label", label);
    element.addEventListener("click", () => pulses.push(key));
    route.append(element);
    return element;
  };
  const previous = routeButton("‹", "Previous connection", "Comma");
  route.append(routeStatus);
  const next = routeButton("›", "Next connection", "Period");
  const drawerScrim = document.createElement("div");
  drawerScrim.className = "reef-drawer-scrim";
  drawerScrim.hidden = true;
  panel.append(drawerScrim);
  const drawer = document.createElement("div");
  drawer.id = "reef-dive-tools";
  drawer.className = "reef-dive-tools";
  drawer.setAttribute("role", "group");
  drawer.setAttribute("aria-label", "Dive tools");
  drawer.hidden = true;
  panel.append(drawer);
  const toolsToggle = button("Tools", "Dive tools");
  toolsToggle.className = "reef-tools-toggle";
  toolsToggle.setAttribute("aria-controls", drawer.id);
  toolsToggle.setAttribute("aria-expanded", "false");
  toolsToggle.hidden = true;
  let move = [0, 0], look = [0, 0], gaze = [0, 0], looking, last, lookOrigin, swipe = 0, turned = false;
  let readingBoard, board;
  let contextTimer, context, tap, reefClick, openingMenu, touchMenu;
  let sampled = browser.performance.now();
  const held = new Set(), pulses = [];
  const pulse = (label, name, key) => {
    const element = button(label, name, ["Tab", "KeyM", "KeyJ", "KeyO"].includes(key) ? utility : tools);
    const activate = () => {
      setDrawer(false);
      if (diving() && ["KeyE", "KeyM"].includes(key)) setBoost(false);
      if (key === "Tab" && onPad) onPad();
      else pulses.push(walking() && key === "KeyJ" ? "KeyN" : key);
    };
    element.addEventListener("pointerdown", event => {
      if (diving()) return;
      event.preventDefault(); event.stopPropagation(); activate();
    });
    element.addEventListener("click", () => {
      if (diving()) activate();
    });
    return element;
  };
  const pad = pulse("Pad", "Open VibePad", "Tab");
  const map = pulse("Map", "Change map view", "KeyM");
  const approach = pulse("Go", "Fly to aimed wall", "KeyE");
  const preview = pulse("Read", "Preview aimed file", "KeyP");
  const paints = pulse("Paint", "Choose paint", "KeyU");
  const notes = pulse("Notes", "Review notes", "KeyJ");
  const buoy = pulse("Buoy", "Drop or retrieve a survey buoy", "KeyO");
  buoy.hidden = true;
  approach.classList.add("touch-approach");
  map.classList.add("touch-map");
  const flight = document.createElement("div"); flight.className = "touch-altitude"; panel.append(flight);
  for (const [label, name, key] of [["Up", "Fly up", "Space"], ["Down", "Fly down", "ControlLeft"],
    ["Fast", "Fly faster", "ShiftLeft"], ["Use", "Use water or paint", "Fire"]]) {
    const element = button(label, name, flight); element.dataset.action = key;
    const reefBoost = () => key === "ShiftLeft" && diving();
    element.addEventListener("pointerdown", event => {
      if (reefBoost()) return;
      event.preventDefault(); event.stopPropagation();
      if (walking() && key === "Fire") { pulses.push("KeyK"); return; }
      if (walking() && key === "Space" && !canvas.hasAttribute("data-library-flight")) { pulses.push("Space"); return; }
      if (walking() && key === "ControlLeft") { pulses.push("KeyO"); return; }
      element.setPointerCapture(event.pointerId); held.add(key);
    });
    element.addEventListener("click", () => {
      if (reefBoost()) setBoost(!held.has(key));
    });
    const release = () => { if (!reefBoost()) held.delete(key); };
    for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) element.addEventListener(type, release);
  }
  const boost = flight.querySelector('[data-action="ShiftLeft"]');
  const applyPaint = flight.querySelector('[data-action="Fire"]');
  function setBoost(active) {
    if (active) held.add("ShiftLeft");
    else held.delete("ShiftLeft");
    if (diving()) boost.setAttribute("aria-pressed", String(active));
  }
  function setDrawer(open) {
    if (drawer.hidden === !open) return;
    if (!open && drawer.contains(document.activeElement)) toolsToggle.focus();
    drawer.hidden = !open;
    drawerScrim.hidden = !open;
    toolsToggle.setAttribute("aria-expanded", String(open));
  }
  toolsToggle.addEventListener("click", () => {
    const open = drawer.hidden;
    if (open) reset();
    setDrawer(open);
  });
  drawerScrim.addEventListener("click", () => setDrawer(false));
  panel.addEventListener("keydown", event => {
    if (event.key !== "Escape" || drawer.hidden) return;
    event.stopPropagation();
    setDrawer(false);
  });
  function setDiveLayout(dive) {
    if (panel.hasAttribute("data-reef") === dive) return;
    panel.toggleAttribute("data-reef", dive);
    toolsToggle.hidden = !dive;
    approach.lastElementChild.textContent = dive ? "Approach" : "Go";
    preview.lastElementChild.textContent = dive ? "Preview" : "Read";
    boost.lastElementChild.textContent = dive ? "Boost" : "Fast";
    applyPaint.innerHTML = svg(dive ? "Paint" : "Use") + `<span class="control-label">${dive ? "Apply" : "Use"}</span>`;
    setBoost(false);
    if (dive) {
      drawer.append(pad, notes, preview, buoy, paints);
      tools.append(map, applyPaint);
    } else {
      boost.removeAttribute("aria-pressed");
      setDrawer(false);
      utility.append(pad, map, notes, buoy);
      tools.append(approach, preview, paints);
      flight.append(applyPaint);
    }
  }
  function bindStick(element, apply, invertY = false) {
    let pointer, origin, range, travel;
    const clear = () => {
      if (pointer !== undefined && element === stick && diving()) setBoost(false);
      pointer = undefined; apply([0, 0]);
      element.style.setProperty("--x", "0px"); element.style.setProperty("--y", "0px");
      element.removeAttribute("data-active");
    };
    element.addEventListener("pointerdown", event => {
      if (pointer !== undefined) return;
      event.preventDefault(); pointer = event.pointerId; origin = [event.clientX, event.clientY];
      const width = diving() ? element.clientWidth : 0;
      range = width ? width * 0.46 : 42;
      travel = width ? width * 0.26 : 30;
      element.setPointerCapture(pointer); element.setAttribute("data-active", "");
    });
    element.addEventListener("pointermove", event => {
      if (event.pointerId !== pointer) return;
      const x = event.clientX - origin[0], y = event.clientY - origin[1], scale = Math.max(range, Math.hypot(x, y));
      apply([x / scale, (invertY ? -y : y) / scale]);
      element.style.setProperty("--x", `${x / scale * travel}px`); element.style.setProperty("--y", `${y / scale * travel}px`);
    });
    for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) element.addEventListener(type, event => {
      if (event.pointerId === pointer) clear();
    });
    return clear;
  }
  const clearMove = bindStick(stick, value => { move = value; }, true);
  const clearLook = bindStick(gazeStick, value => { gaze = value; });
  function reset() {
    clearMove(); clearLook(); look = [0, 0]; looking = undefined;
    readingBoard = undefined; board = undefined;
    browser.clearTimeout(contextTimer);
    context = tap = reefClick = undefined;
    held.clear(); pulses.length = 0; sampled = browser.performance.now();
    if (diving()) setBoost(false);
    setDrawer(false);
  }
  canvas.addEventListener("pointerdown", event => {
    if (event.pointerType === "mouse" || looking !== undefined || panel.hidden) return;
    event.preventDefault(); looking = event.pointerId; lookOrigin = [event.clientX, event.clientY]; swipe = 0; turned = false; last = [event.clientX, event.clientY]; canvas.setPointerCapture(looking);
    readingBoard = boardAt(event, canvas);
    openingMenu = false;
    touchMenu = !diving() && !walking() && canvas.hasAttribute("data-action-menu");
    if (!touchMenu && !diving() && !walking() && readingBoard === undefined) {
      const rect = canvas.getBoundingClientRect();
      const point = [event.clientX - rect.left, event.clientY - rect.top];
      contextTimer = browser.setTimeout(() => {
        openingMenu = true;
        context = point;
      }, 450);
    }
  });
  canvas.addEventListener("pointermove", event => {
    if (event.pointerId !== looking) return;
    if (openingMenu || touchMenu) return;
    if (Math.hypot(event.clientX - lookOrigin[0], event.clientY - lookOrigin[1]) > 8) {
      browser.clearTimeout(contextTimer);
    }
    const x = event.clientX - last[0], y = event.clientY - last[1];
    if (readingBoard !== undefined) {
      board = [readingBoard, (board?.[0] === readingBoard ? board[1] : 0) - y];
    } else if (canvas.hasAttribute("data-touch-reading") && Math.hypot(...move) < 0.1) {
      swipe += x;
      if (!turned && Math.abs(swipe) > 48 && Math.abs(swipe) > Math.abs(event.clientY - lookOrigin[1]) * 1.5) {
        pulses.push(swipe < 0 ? "ArrowRight" : "ArrowLeft"); turned = true; look[1] = 0;
      }
      if (!turned) look[1] += y;
    } else { look[0] += x * 2; look[1] += y * 2; }
    last = [event.clientX, event.clientY];
  });
  for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) canvas.addEventListener(type, event => {
    if (event.pointerId !== looking) return;
    browser.clearTimeout(contextTimer);
    looking = undefined;
    if (touchMenu && type === "pointerup") {
      const rect = canvas.getBoundingClientRect();
      tap = [event.clientX - rect.left, event.clientY - rect.top];
    }
  });
  function refresh() {
    const hidden = !enabled() ||
      !document.documentElement.hasAttribute("data-playing") ||
      !browser.matchMedia("(pointer: coarse)").matches || canvas.hidden ||
      Boolean(document.querySelector("dialog[open]")) || canvas.hasAttribute("data-library-map") || document.hidden;
    if (!hidden) {
      const foot = walking();
      const dive = diving();
      setDiveLayout(dive);
      if (dive && canvas.hasAttribute("data-touch-reading")) setBoost(false);
      if (buoy.hidden === dive) buoy.hidden = !dive;
      panel.setAttribute("aria-label", dive ? "Bathyscaphe controls" : foot ? "Touch walking controls" : "Touch flight controls");
      applyPaint.setAttribute("aria-label", dive ? "Apply selected paint" : foot ? "Use heat" : "Use water or paint");
      pad.setAttribute("aria-label", foot ? "Open Stone Pad" : "Open VibePad");
      approach.setAttribute("aria-label", dive ? "Approach aimed file" : foot ? "Open aimed scroll" : "Fly to aimed wall");
      const airborne = canvas.hasAttribute("data-library-flight");
      flight.querySelector('[data-action="Space"]').setAttribute("aria-label", dive ? "Ascend" : foot && !airborne ? "Take off" : "Fly up");
      flight.querySelector('[data-action="ControlLeft"]').setAttribute("aria-label", dive ? "Descend" : foot ? "Land" : "Fly down");
      boost.setAttribute("aria-label", dive ? "Boost thrusters" : "Fly faster");
      for (const element of flight.children) {
        const hide = foot && !airborne && ["ControlLeft", "ShiftLeft"].includes(element.dataset.action);
        if (element.hidden !== hide) element.hidden = hide;
      }
    }
    if (hidden) reset();
    if (panel.hidden !== hidden) panel.hidden = hidden;
    canvas.toggleAttribute("data-touch-controls", !hidden);
  }
  const viewport = canvas.parentElement;
  viewport.append(panel);
  const observer = new browser.MutationObserver(refresh);
  observer.observe(document.documentElement, { attributeFilter: ["data-playing"] });
  observer.observe(viewport, { subtree: true, attributeFilter: ["open", "hidden", "data-touch-reading", "data-library-map", "data-library-flight"] });
  browser.addEventListener("blur", reset); document.addEventListener("visibilitychange", refresh);
  browser.matchMedia("(pointer: coarse)").addEventListener("change", refresh);
  refresh();
  return {
    take() {
      const now = browser.performance.now(), seconds = Math.min(0.05, Math.max(0, (now - sampled) / 1000));
      sampled = now;
      const value = { enabled: !panel.hidden, move, look, board, context, tap, reef_click: reefClick, aim: gaze.map(axis => axis * 800 * seconds), held: [...held], pulses: pulses.splice(0) };
      look = [0, 0]; board = context = tap = reefClick = undefined; return JSON.stringify(value);
    },
    reefClick(event) {
      const rect = canvas.getBoundingClientRect();
      reefClick = [event.clientX - rect.left, event.clientY - rect.top];
    },
    connectionRoute(total, position) {
      route.hidden = total === 0;
      routeStatus.textContent = position ? position.join("/") : "Connections";
      previous.disabled = position?.[0] === 1;
      next.disabled = Boolean(position && position[0] === position[1]);
    },
    reset,
  };
}

function boardAt(event, canvas) {
  if (!canvas.dataset.boardAreas) return undefined;
  const rect = canvas.getBoundingClientRect();
  const x = event.clientX - rect.left, y = event.clientY - rect.top;
  for (const [index, corners] of JSON.parse(canvas.dataset.boardAreas)) {
    const sides = corners.map(([ax, ay], i) => {
      const [bx, by] = corners[(i + 1) % corners.length];
      return (bx - ax) * (y - ay) - (by - ay) * (x - ax);
    });
    if (sides.every(side => side >= 0) || sides.every(side => side <= 0)) return index;
  }
}
