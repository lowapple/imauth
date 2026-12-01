"use strict";

(() => {
  const canvas = document.getElementById("screen");
  const ctx = canvas.getContext("2d");
  const stage = document.getElementById("stage");
  const overlay = document.getElementById("overlay");
  const overlayText = document.getElementById("overlay-text");
  const statusEl = document.getElementById("status");
  const tabsEl = document.getElementById("tabs");
  const sink = document.getElementById("sink");
  const keysBar = document.getElementById("keys");
  const coarse = window.matchMedia("(pointer: coarse)").matches;

  const STATUS_TEXT = {
    connecting: "연결 중",
    live: "연결됨",
    "no-browser": "진행 중인 로그인이 없습니다. 앱에서 로그인을 시작하면 이 화면에 로그인 창이 나옵니다.",
    "no-login": "열린 로그인 창이 없습니다. 로그인이 끝났으면 앱으로 돌아가세요.",
    reconnecting: "연결이 끊겨 다시 연결하는 중",
    taken: "다른 화면에서 이 로그인 창을 열었습니다. 여기서 계속하려면 누르세요.",
  };

  let ws = null;
  let retryDelay = 500;
  let viewport = null;
  let frameW = 0;
  let frameH = 0;
  let drawing = false;
  let pendingFrame = null;
  // Text the remote field holds for the input: committed text, and the
  // uncommitted IME composition it shows on top of it.
  let synced = "";
  let preedit = "";
  let composing = false;
  let shift = 0;
  let lastFocus = null;
  // Generation of the page whose frame is on screen. Input carries it, and
  // the server drops input aimed at a page that is no longer shown.
  let shownGeneration = 0;

  function connected() {
    return ws !== null && ws.readyState === WebSocket.OPEN;
  }

  function send(message) {
    if (!connected()) return false;
    ws.send(JSON.stringify(message));
    return true;
  }

  function sendInput(message) {
    return send({ ...message, g: shownGeneration });
  }

  function setStatus(state) {
    const text = STATUS_TEXT[state] || state;
    const transient = state === "live" || state === "connecting" || state === "reconnecting";
    statusEl.textContent = transient ? text : "대기";
    overlay.dataset.state = state;
    if (state === "live") {
      overlay.hidden = true;
    } else {
      overlay.hidden = false;
      overlayText.textContent = text;
    }
  }

  // ---- viewport -------------------------------------------------------------

  // "auto" (default): the server measures each page and, when it is wider
  // than the viewer, lays it out at its own width and shrinks it to fit, so
  // nothing is cut off or slides sideways. −/+ pick a fixed zoom instead;
  // tapping the zoom label returns to auto.
  const ZOOM_LEVELS = [0.5, 0.67, 0.8, 1, 1.25];
  const zoomLabel = document.getElementById("zoom-level");
  let zoom = "auto";
  let fitScale = 1;
  try {
    const saved = localStorage.getItem("imauth-viewer-zoom");
    if (saved !== null && ZOOM_LEVELS.includes(Number(saved))) zoom = Number(saved);
  } catch (_) {
    // Storage can be unavailable (private mode); auto is fine.
  }
  let stageSize = null;
  // Only a page the user just opened, or the "continue here" tap, takes the
  // browser over from another viewer; reconnects and resizes do not.
  let claimNext = true;

  function renderZoom() {
    if (zoom === "auto") {
      zoomLabel.textContent = fitScale < 0.995 ? `자동 ${Math.round(fitScale * 100)}%` : "자동";
    } else {
      zoomLabel.textContent = Math.round(zoom * 100) + "%";
    }
  }

  function measureViewport(force) {
    const stageWidth = Math.round(stage.clientWidth);
    const stageHeight = Math.round(stage.clientHeight);
    if (stageWidth < 50 || stageHeight < 50) return;
    // On phones the keyboard shrinks the page; keep the remote size unless the
    // width changes (rotation), so the login page does not reflow while typing.
    if (!force && coarse && stageSize && stageSize.width === stageWidth && stageHeight < stageSize.height) return;
    if (!force && stageSize && stageSize.width === stageWidth && stageSize.height === stageHeight) return;
    stageSize = { width: stageWidth, height: stageHeight };
    const manual = zoom === "auto" ? 1 : zoom;
    viewport = {
      t: "viewport",
      width: Math.round(stageWidth / manual),
      height: Math.round(stageHeight / manual),
      dpr: Math.min(Math.max((window.devicePixelRatio || 1) * manual, 1), 2),
      mobile: coarse,
      touch: coarse || navigator.maxTouchPoints > 0,
      fit: zoom === "auto",
      claim: claimNext,
    };
    canvas.style.width = stageWidth + "px";
    canvas.style.height = stageHeight + "px";
    renderZoom();
    if (send(viewport)) claimNext = false;
  }

  function setZoom(next) {
    zoom = next;
    if (zoom === "auto") fitScale = 1;
    try {
      if (zoom === "auto") localStorage.removeItem("imauth-viewer-zoom");
      else localStorage.setItem("imauth-viewer-zoom", String(zoom));
    } catch (_) {
      // Not remembered; still applied for this page.
    }
    measureViewport(true);
  }

  function changeZoom(step) {
    // From auto, step from the scale auto is currently showing.
    const current = zoom === "auto" ? fitScale : zoom;
    const candidates = step < 0 ? ZOOM_LEVELS.filter((level) => level < current - 0.01).reverse() : ZOOM_LEVELS.filter((level) => level > current + 0.01);
    if (candidates.length) setZoom(candidates[0]);
  }
  document.getElementById("zoom-out").addEventListener("click", () => changeZoom(-1));
  document.getElementById("zoom-in").addEventListener("click", () => changeZoom(1));
  zoomLabel.addEventListener("click", () => setZoom("auto"));

  let resizeTimer = 0;
  function scheduleMeasure() {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => measureViewport(false), 150);
  }
  window.addEventListener("resize", scheduleMeasure);

  // Keep the page and the key strip above the on-screen keyboard.
  function fitVisualViewport() {
    const vv = window.visualViewport;
    if (!vv) return;
    document.body.style.height = vv.height + "px";
    document.body.style.transform = vv.offsetTop ? `translateY(${vv.offsetTop}px)` : "";
    revealFocused();
  }
  if (window.visualViewport) {
    window.visualViewport.addEventListener("resize", fitVisualViewport);
    window.visualViewport.addEventListener("scroll", fitVisualViewport);
  }

  function revealFocused() {
    let next = 0;
    if (lastFocus && lastFocus.editable === true && document.activeElement === sink && frameH) {
      const scale = canvas.getBoundingClientRect().height / frameH || 1;
      const bottom = (lastFocus.bottom || 0) * scale;
      const visible = stage.clientHeight;
      if (bottom + 12 > visible) next = Math.min(bottom + 12 - visible, (lastFocus.top || 0) * scale);
    }
    if (next !== shift) {
      shift = Math.max(0, next);
      layer.style.transform = shift ? `translateY(${-shift}px)` : "";
    }
  }

  // ---- frames ---------------------------------------------------------------

  async function drawFrame(buffer) {
    const view = new DataView(buffer);
    const headerLength = view.getUint32(0);
    const header = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, 4, headerLength)));
    const blob = new Blob([new Uint8Array(buffer, 4 + headerLength)], { type: "image/jpeg" });
    const bitmap = await createImageBitmap(blob);
    if (canvas.width !== bitmap.width || canvas.height !== bitmap.height) {
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
    }
    ctx.drawImage(bitmap, 0, 0);
    bitmap.close();
    frameW = header.w || viewport?.width || bitmap.width;
    frameH = header.h || viewport?.height || bitmap.height;
    if (header.g !== shownGeneration) {
      shownGeneration = header.g;
      resetSink();
    }
    renderHotspots();
  }

  async function onFrame(buffer) {
    if (drawing) {
      pendingFrame = buffer;
      return;
    }
    drawing = true;
    try {
      await drawFrame(buffer);
      while (pendingFrame) {
        const next = pendingFrame;
        pendingFrame = null;
        await drawFrame(next);
      }
    } catch (_) {
      // A broken frame is skipped; the next one repaints everything.
    } finally {
      drawing = false;
    }
  }

  // ---- connection -----------------------------------------------------------

  function connect() {
    const scheme = location.protocol === "https:" ? "wss:" : "ws:";
    ws = new WebSocket(`${scheme}//${location.host}/ws`);
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      retryDelay = 500;
      viewport = null;
      shownGeneration = 0;
      resetSink();
      measureViewport(true);
    };
    ws.onmessage = (event) => {
      if (typeof event.data !== "string") {
        onFrame(event.data);
        return;
      }
      let message;
      try {
        message = JSON.parse(event.data);
      } catch (_) {
        return;
      }
      if (message.t === "status") setStatus(message.state);
      else if (message.t === "tabs") renderTabs(message.items || [], message.active);
      else if (message.t === "focus") applyFocus(message);
      else if (message.t === "fields") {
        // Kept even if it arrives before the first frame of its page; it is
        // applied once that page is on screen.
        latestFields = { g: message.g, rects: Array.isArray(message.rects) ? message.rects : [] };
        renderHotspots();
      }
      else if (message.t === "fit") {
        fitScale = typeof message.scale === "number" ? message.scale : 1;
        renderZoom();
      }
    };
    ws.onclose = () => {
      setStatus("reconnecting");
      setTimeout(connect, retryDelay);
      retryDelay = Math.min(retryDelay * 2, 5000);
    };
  }

  overlay.addEventListener("click", () => {
    if (overlay.dataset.state === "taken") {
      claimNext = true;
      measureViewport(true);
    }
  });

  let activeTab = null;
  function renderTabs(items, active) {
    if (active !== activeTab) {
      // A popup or closed tab moved the view; old input belongs to the old page.
      if (activeTab !== null) resetSink();
      activeTab = active;
    }
    tabsEl.hidden = items.length < 2;
    tabsEl.replaceChildren(
      ...items.map((item) => {
        const option = document.createElement("option");
        option.value = item.id;
        option.textContent = item.title || item.url || "탭";
        option.selected = item.id === active;
        return option;
      }),
    );
  }
  tabsEl.addEventListener("change", () => {
    resetSink();
    send({ t: "tab", id: tabsEl.value });
  });

  // ---- pointer and touch ----------------------------------------------------

  function toRemote(event) {
    const rect = canvas.getBoundingClientRect();
    const w = frameW || viewport?.width || rect.width;
    const h = frameH || viewport?.height || rect.height;
    return {
      x: Math.max(0, ((event.clientX - rect.left) / rect.width) * w),
      y: Math.max(0, ((event.clientY - rect.top) / rect.height) * h),
    };
  }

  function modifiers(event) {
    return (event.altKey ? 1 : 0) | (event.ctrlKey ? 2 : 0) | (event.metaKey ? 4 : 0) | (event.shiftKey ? 8 : 0);
  }

  const BUTTONS = ["left", "middle", "right"];
  // One finger at a time: extra fingers are ignored (zoom has its own
  // buttons), which keeps the CDP touch sequence valid.
  let touchId = null;
  let lastClick = { time: 0, x: 0, y: 0, count: 0 };
  let moveQueued = null;

  function queueMove(message) {
    const pending = moveQueued === null;
    moveQueued = message;
    if (pending) {
      requestAnimationFrame(() => {
        if (moveQueued) sendInput(moveQueued);
        moveQueued = null;
      });
    }
  }

  function flushMove() {
    if (moveQueued) sendInput(moveQueued);
    moveQueued = null;
  }

  // The remote field's composition belongs to its page; a new page or field
  // starts empty without anything to cancel.
  function resetSink() {
    sink.value = "";
    synced = "";
    preedit = "";
  }

  const layer = document.getElementById("layer");
  const hotspotLayer = document.getElementById("hotspots");
  const onHotspot = (event) => event.target instanceof HTMLInputElement && hotspotLayer.contains(event.target);

  // Pointer input comes from the whole layer: the canvas and the transparent
  // field inputs laid over it.
  layer.addEventListener("pointerdown", (event) => {
    const hotspot = onHotspot(event);
    // A tap on a field input keeps its default: that native tap is what makes
    // iOS raise the keyboard. Elsewhere the default (selection, focus loss) is
    // not wanted.
    if (!hotspot) event.preventDefault();
    if (event.pointerType !== "mouse" && touchId !== null) return;
    if (!hotspot) layer.setPointerCapture(event.pointerId);
    const point = toRemote(event);
    // Commit any half-composed Korean syllable before focus moves.
    composing = false;
    syncSink();
    resetSink();
    if (hotspot) placeSink(event.target.getBoundingClientRect());
    else placeSinkAt(event.clientX, event.clientY);
    if (event.pointerType === "mouse") {
      const now = performance.now();
      const near = Math.abs(point.x - lastClick.x) < 5 && Math.abs(point.y - lastClick.y) < 5;
      lastClick = { time: now, x: point.x, y: point.y, count: now - lastClick.time < 400 && near ? lastClick.count + 1 : 1 };
      sendInput({ t: "mouse", type: "mousePressed", ...point, button: BUTTONS[event.button] || "left", buttons: event.buttons, clickCount: Math.min(lastClick.count, 3), modifiers: modifiers(event) });
    } else {
      touchId = event.pointerId;
      sendInput({ t: "touch", type: "touchStart", points: [{ id: 0, ...point }] });
    }
  });

  layer.addEventListener("pointermove", (event) => {
    const point = toRemote(event);
    if (event.pointerType === "mouse") {
      queueMove({ t: "mouse", type: "mouseMoved", ...point, button: "none", buttons: event.buttons, modifiers: modifiers(event) });
    } else if (event.pointerId === touchId) {
      queueMove({ t: "touch", type: "touchMove", points: [{ id: 0, ...point }] });
    }
  });

  function endPointer(event, cancelled) {
    const point = toRemote(event);
    if (event.pointerType === "mouse") {
      flushMove();
      sendInput({ t: "mouse", type: "mouseReleased", ...point, button: BUTTONS[event.button] || "left", buttons: event.buttons, clickCount: Math.min(lastClick.count, 3), modifiers: modifiers(event) });
    } else if (event.pointerId === touchId) {
      flushMove();
      touchId = null;
      sendInput({ t: "touch", type: cancelled ? "touchCancel" : "touchEnd", points: [] });
    } else {
      return;
    }
    // Mouse: focus the input so typing goes to the remote field. On touch
    // screens the keyboard comes from tapping a field input (see focusin).
    if (event.pointerType === "mouse") sink.focus({ preventScroll: true });
  }
  layer.addEventListener("pointerup", (event) => endPointer(event, false));
  layer.addEventListener("pointercancel", (event) => endPointer(event, true));
  layer.addEventListener("contextmenu", (event) => event.preventDefault());

  // A field input got focus from a real tap, so the keyboard is up. Hand the
  // focus to the input lying over that field; moving focus between inputs
  // keeps the keyboard.
  hotspotLayer.addEventListener("focusin", (event) => {
    if (!(event.target instanceof HTMLInputElement)) return;
    placeSink(event.target.getBoundingClientRect());
    sink.focus({ preventScroll: true });
  });

  let latestFields = { g: -1, rects: [] };
  function renderHotspots() {
    const fieldRects = latestFields.g === shownGeneration ? latestFields.rects : [];
    const rect = canvas.getBoundingClientRect();
    const scale = frameW ? rect.width / frameW : 1;
    const nodes = hotspotLayer.children;
    while (nodes.length < fieldRects.length) {
      const input = document.createElement("input");
      input.type = "text";
      input.tabIndex = -1;
      input.autocomplete = "off";
      input.setAttribute("autocorrect", "off");
      input.setAttribute("autocapitalize", "off");
      input.setAttribute("aria-hidden", "true");
      hotspotLayer.appendChild(input);
    }
    for (let i = 0; i < nodes.length; i += 1) {
      const node = nodes[i];
      const field = fieldRects[i];
      node.hidden = !field;
      if (!field) continue;
      const [x, y, w, h] = field;
      node.style.left = `${x * scale}px`;
      node.style.top = `${y * scale}px`;
      node.style.width = `${w * scale}px`;
      node.style.height = `${h * scale}px`;
    }
  }

  layer.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      const scale = event.deltaMode === 1 ? 40 : event.deltaMode === 2 ? 400 : 1;
      sendInput({ t: "wheel", ...toRemote(event), dx: event.deltaX * scale, dy: event.deltaY * scale, modifiers: modifiers(event) });
    },
    { passive: false },
  );

  // ---- text and keys --------------------------------------------------------

  // The input is a real text field lying invisibly over the remote field, so
  // the phone or desktop IME composes Korean on the spot. Its value is diffed
  // against what the remote field holds: removed text becomes Backspace, the
  // uncommitted IME composition is shown by the remote field itself
  // (Input.imeSetComposition), and committed text is inserted, which also ends
  // that composition. Keyboards that edit without composition events (the iOS
  // Korean keyboard replaces ㄱ with 가) still arrive as plain diffs.
  const MAX_BACKSPACE = 64;
  const MAX_TEXT = 1000;
  const MAX_COMPOSITION = 256;

  function syncSink() {
    // While disconnected nothing is sent and nothing is marked as sent; the
    // input is cleared on reconnect because the remote field is unknown.
    if (!connected()) return;
    const before = [...synced];
    const after = [...sink.value];
    let common = 0;
    while (common < before.length && common < after.length && before[common] === after[common]) common += 1;
    const removed = before.length - common;
    if (removed > 0 && preedit) {
      // Backspace would eat the composition first; drop it before deleting.
      sendInput({ t: "ime", text: "" });
      preedit = "";
    }
    for (let left = removed; left > 0; left -= MAX_BACKSPACE) {
      sendInput({ t: "key", key: "Backspace", repeat: Math.min(left, MAX_BACKSPACE) });
    }
    const tail = after.slice(common);
    if (composing && tail.length <= MAX_COMPOSITION) {
      const text = tail.join("");
      if (text !== preedit) sendInput({ t: "ime", text });
      preedit = text;
      synced = before.slice(0, common).join("");
      return;
    }
    if (tail.length === 0 && preedit) sendInput({ t: "ime", text: "" });
    for (let start = 0; start < tail.length; start += MAX_TEXT) {
      sendInput({ t: "text", text: tail.slice(start, start + MAX_TEXT).join("") });
    }
    preedit = "";
    synced = sink.value;
  }

  sink.addEventListener("compositionstart", () => {
    composing = true;
  });
  sink.addEventListener("compositionupdate", () => {
    // The value already holds the new composition when "input" fires; some
    // browsers fire it late, so update from here too.
    queueMicrotask(syncSink);
  });
  sink.addEventListener("compositionend", () => {
    composing = false;
    syncSink();
  });
  sink.addEventListener("input", syncSink);
  // Some phone keyboards report Backspace on an empty field only as
  // beforeinput (keyCode 229 on keydown); forward it as a remote Backspace.
  sink.addEventListener("beforeinput", (event) => {
    if (event.inputType === "deleteContentBackward" && sink.value === "" && !composing) {
      event.preventDefault();
      pressKey("Backspace", 0);
    }
  });

  // Lays the input over a rectangle of the screen (viewer coordinates), so
  // the IME candidate window and iOS's scroll-into-view work on the field.
  function placeSink(rect) {
    const box = layer.getBoundingClientRect();
    sink.style.left = `${Math.max(0, rect.left - box.left)}px`;
    sink.style.top = `${Math.max(0, rect.top - box.top)}px`;
    sink.style.width = `${Math.max(1, rect.width)}px`;
    sink.style.height = `${Math.max(1, rect.height)}px`;
  }

  function placeSinkAt(clientX, clientY) {
    placeSink({ left: clientX, top: clientY, width: 1, height: 1 });
  }

  // Remote field geometry (page CSS pixels) to viewer coordinates.
  function placeSinkOnField(info) {
    if (!frameW || typeof info.left !== "number" || typeof info.top !== "number") return;
    const rect = canvas.getBoundingClientRect();
    const scale = rect.width / frameW;
    placeSink({
      left: rect.left + info.left * scale,
      top: rect.top + info.top * scale,
      width: (info.width || 1) * scale,
      height: ((info.bottom || info.top) - info.top) * scale,
    });
  }

  const PASSTHROUGH = new Set(["Enter", "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown", "Delete"]);

  function pressKey(key, mods) {
    composing = false;
    syncSink();
    sendInput({ t: "key", key, modifiers: mods || 0 });
    if (key !== "Backspace") resetSink();
  }

  sink.addEventListener("keydown", (event) => {
    if (event.isComposing || event.keyCode === 229) return;
    const mods = modifiers(event);
    if (PASSTHROUGH.has(event.key) || (event.key === "Backspace" && sink.value === "")) {
      event.preventDefault();
      pressKey(event.key, mods);
      return;
    }
    // Copy, cut and paste stay with the local input (the remote clipboard
    // is not the user's); select-all and undo/redo go to the remote field.
    if ((event.ctrlKey || event.metaKey) && event.key.length === 1 && "ayz".includes(event.key.toLowerCase())) {
      event.preventDefault();
      pressKey(event.key, mods);
    }
  });

  for (const button of document.querySelectorAll("#keys button")) {
    // Keep the field focused so the keyboard stays open.
    button.addEventListener("pointerdown", (event) => event.preventDefault());
    button.addEventListener("click", () => {
      if (button.dataset.key === "Backspace" && sink.value !== "") {
        sink.value = [...sink.value].slice(0, -1).join("");
        syncSink();
        return;
      }
      pressKey(button.dataset.key, 0);
    });
  }

  function applyFocus(info) {
    lastFocus = info;
    if (info.editable === true) placeSinkOnField(info);
    if (info.editable === false) {
      resetSink();
      if (coarse) sink.blur();
      revealFocused();
      return;
    }
    const secret = info.type === "password";
    if ((sink.type === "password") !== secret) sink.type = secret ? "password" : "text";
    sink.autocomplete = info.autocomplete === "one-time-code" ? "one-time-code" : "off";
    const mode = ["numeric", "decimal", "tel", "email", "url"].includes(info.inputmode) ? info.inputmode : info.type === "email" ? "email" : info.type === "tel" ? "tel" : info.type === "number" ? "numeric" : "text";
    sink.inputMode = mode;
    if (document.activeElement !== sink) sink.focus({ preventScroll: true });
    revealFocused();
  }

  // The key strip stands in for keys a phone keyboard lacks (Tab, a remote
  // Backspace on an empty field); it shows only while typing on a phone.
  sink.addEventListener("focus", () => {
    if (coarse) keysBar.hidden = false;
  });
  sink.addEventListener("blur", () => {
    // Closing the keyboard mid-syllable commits it, as a tap elsewhere does;
    // otherwise the remote field keeps an uncommitted composition.
    composing = false;
    syncSink();
    shift = 0;
    layer.style.transform = "";
    keysBar.hidden = true;
  });

  // Navigation leaves the field the input was typing into.
  for (const [id, action] of [["back", "back"], ["reload", "reload"]]) {
    document.getElementById(id).addEventListener("click", () => {
      resetSink();
      sendInput({ t: "nav", action });
    });
  }

  setStatus("connecting");
  connect();
})();
