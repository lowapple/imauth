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
  const coarse = window.matchMedia("(pointer: coarse)").matches;

  const STATUS_TEXT = {
    connecting: "연결 중",
    live: "연결됨",
    "no-browser": "진행 중인 로그인이 없습니다. 앱에서 로그인을 시작하면 이 화면에 로그인 창이 나옵니다.",
    "no-login": "열린 로그인 창이 없습니다. 로그인이 끝났으면 앱으로 돌아가세요.",
    reconnecting: "연결이 끊겨 다시 연결하는 중",
  };

  let ws = null;
  let retryDelay = 500;
  let viewport = null;
  let frameW = 0;
  let frameH = 0;
  let drawing = false;
  let pendingFrame = null;
  let synced = "";
  let composing = false;
  let shift = 0;
  let lastFocus = null;

  function send(message) {
    if (ws && ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(message));
  }

  function setStatus(state) {
    const text = STATUS_TEXT[state] || state;
    const transient = state === "live" || state === "connecting" || state === "reconnecting";
    statusEl.textContent = transient ? text : "대기";
    if (state === "live") {
      overlay.hidden = true;
    } else {
      overlay.hidden = false;
      overlayText.textContent = text;
    }
  }

  // ---- viewport -------------------------------------------------------------

  // Zoom below 100% gives the remote page a wider viewport and shrinks it to
  // fit, so pages wider than the phone are not cut off.
  const ZOOM_LEVELS = [0.5, 0.67, 0.8, 1, 1.25];
  const zoomLabel = document.getElementById("zoom-level");
  let zoom = 1;
  try {
    const saved = Number(localStorage.getItem("imauth-viewer-zoom"));
    if (ZOOM_LEVELS.includes(saved)) zoom = saved;
  } catch (_) {
    // Storage can be unavailable (private mode); 100% is fine.
  }
  let stageSize = null;

  function measureViewport(force) {
    const stageWidth = Math.round(stage.clientWidth);
    const stageHeight = Math.round(stage.clientHeight);
    if (stageWidth < 50 || stageHeight < 50) return;
    // On phones the keyboard shrinks the page; keep the remote size unless the
    // width changes (rotation), so the login page does not reflow while typing.
    if (!force && coarse && stageSize && stageSize.width === stageWidth && stageHeight < stageSize.height) return;
    if (!force && stageSize && stageSize.width === stageWidth && stageSize.height === stageHeight) return;
    stageSize = { width: stageWidth, height: stageHeight };
    viewport = {
      t: "viewport",
      width: Math.round(stageWidth / zoom),
      height: Math.round(stageHeight / zoom),
      dpr: Math.min(Math.max((window.devicePixelRatio || 1) * zoom, 1), 2),
      mobile: coarse,
      touch: coarse || navigator.maxTouchPoints > 0,
    };
    canvas.style.width = stageWidth + "px";
    canvas.style.height = stageHeight + "px";
    zoomLabel.textContent = Math.round(zoom * 100) + "%";
    send(viewport);
  }

  function changeZoom(step) {
    const index = ZOOM_LEVELS.indexOf(zoom) + step;
    if (index < 0 || index >= ZOOM_LEVELS.length) return;
    zoom = ZOOM_LEVELS[index];
    try {
      localStorage.setItem("imauth-viewer-zoom", String(zoom));
    } catch (_) {
      // Not remembered; still applied for this page.
    }
    measureViewport(true);
  }
  document.getElementById("zoom-out").addEventListener("click", () => changeZoom(-1));
  document.getElementById("zoom-in").addEventListener("click", () => changeZoom(1));

  let resizeTimer = 0;
  function scheduleMeasure() {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => measureViewport(false), 150);
  }
  window.addEventListener("resize", scheduleMeasure);

  // Keep the input bar above the on-screen keyboard.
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
      canvas.style.transform = shift ? `translateY(${-shift}px)` : "";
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
      send({ t: "ack" });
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
    };
    ws.onclose = () => {
      setStatus("reconnecting");
      setTimeout(connect, retryDelay);
      retryDelay = Math.min(retryDelay * 2, 5000);
    };
  }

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
  const touches = new Map();
  let lastClick = { time: 0, x: 0, y: 0, count: 0 };
  let moveQueued = null;

  function touchPoints() {
    return [...touches.entries()].map(([id, p]) => ({ id, x: p.x, y: p.y }));
  }

  function resetSink() {
    sink.value = "";
    synced = "";
  }

  canvas.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    canvas.setPointerCapture(event.pointerId);
    const point = toRemote(event);
    // Commit any half-composed Korean syllable before focus moves.
    composing = false;
    syncSink();
    resetSink();
    if (event.pointerType === "mouse") {
      const now = performance.now();
      const near = Math.abs(point.x - lastClick.x) < 5 && Math.abs(point.y - lastClick.y) < 5;
      lastClick = { time: now, x: point.x, y: point.y, count: now - lastClick.time < 400 && near ? lastClick.count + 1 : 1 };
      send({ t: "mouse", type: "mousePressed", ...point, button: BUTTONS[event.button] || "left", buttons: event.buttons, clickCount: Math.min(lastClick.count, 3), modifiers: modifiers(event) });
    } else {
      touches.set(event.pointerId, point);
      send({ t: "touch", type: "touchStart", points: touchPoints() });
    }
  });

  canvas.addEventListener("pointermove", (event) => {
    const point = toRemote(event);
    if (event.pointerType === "mouse") {
      const pending = moveQueued === null;
      moveQueued = { t: "mouse", type: "mouseMoved", ...point, button: "none", buttons: event.buttons, modifiers: modifiers(event) };
      if (pending) {
        requestAnimationFrame(() => {
          send(moveQueued);
          moveQueued = null;
        });
      }
    } else if (touches.has(event.pointerId)) {
      touches.set(event.pointerId, point);
      send({ t: "touch", type: "touchMove", points: touchPoints() });
    }
  });

  function endPointer(event, cancelled) {
    const point = toRemote(event);
    if (event.pointerType === "mouse") {
      send({ t: "mouse", type: "mouseReleased", ...point, button: BUTTONS[event.button] || "left", buttons: event.buttons, clickCount: Math.min(lastClick.count, 3), modifiers: modifiers(event) });
    } else if (touches.has(event.pointerId)) {
      touches.delete(event.pointerId);
      send({ t: "touch", type: cancelled ? "touchCancel" : "touchEnd", points: touchPoints() });
    }
    // Focusing inside the gesture is what lets phones raise the keyboard; the
    // focus probe that follows hides it again when the tap was not on a field.
    sink.focus({ preventScroll: true });
  }
  canvas.addEventListener("pointerup", (event) => endPointer(event, false));
  canvas.addEventListener("pointercancel", (event) => endPointer(event, true));
  canvas.addEventListener("contextmenu", (event) => event.preventDefault());

  canvas.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      const scale = event.deltaMode === 1 ? 40 : event.deltaMode === 2 ? 400 : 1;
      send({ t: "wheel", ...toRemote(event), dx: event.deltaX * scale, dy: event.deltaY * scale, modifiers: modifiers(event) });
    },
    { passive: false },
  );

  // ---- text and keys --------------------------------------------------------

  // The input bar is a real text field so the phone or desktop IME composes
  // Korean normally. Whatever it commits is diffed against what the remote
  // field already received and sent as Backspace + insertText.
  function syncSink() {
    if (composing) return;
    const value = sink.value;
    const before = [...synced];
    const after = [...value];
    let common = 0;
    while (common < before.length && common < after.length && before[common] === after[common]) common += 1;
    const removed = before.length - common;
    if (removed > 0) send({ t: "key", key: "Backspace", repeat: Math.min(removed, 64) });
    const added = after.slice(common).join("");
    if (added) send({ t: "text", text: added });
    synced = value;
  }

  sink.addEventListener("compositionstart", () => {
    composing = true;
  });
  sink.addEventListener("compositionend", () => {
    composing = false;
    syncSink();
  });
  sink.addEventListener("input", (event) => {
    if (event.isComposing) return;
    syncSink();
  });

  const PASSTHROUGH = new Set(["Enter", "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown", "Delete"]);

  function pressKey(key, mods) {
    composing = false;
    syncSink();
    send({ t: "key", key, modifiers: mods || 0 });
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
    if ((event.ctrlKey || event.metaKey) && "acxyz".includes(event.key.toLowerCase()) && event.key.length === 1) {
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

  sink.addEventListener("blur", () => {
    shift = 0;
    canvas.style.transform = "";
  });

  // Navigation leaves the field the input bar was typing into.
  for (const [id, action] of [["back", "back"], ["reload", "reload"]]) {
    document.getElementById(id).addEventListener("click", () => {
      resetSink();
      send({ t: "nav", action });
    });
  }

  setStatus("connecting");
  connect();
})();
