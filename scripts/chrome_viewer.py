"""CDP screencast viewer for user-driven logins.

Serves a small web page (scripts/viewer/) and one WebSocket per viewer tab.
Each WebSocket attaches its own CDP session to the login tab, emulates the
viewer's screen size and touch support, streams JPEG frames with
acknowledgement-based backpressure, and forwards pointer, touch, IME
composition, text and key input. The viewer never starts the browser: it only reads targets from the
Chromium that an active login already started through the CDP relay.
"""

from __future__ import annotations

import asyncio
import json
import logging
import math
import struct
import urllib.error
import urllib.request
from collections.abc import Callable
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

log = logging.getLogger("chrome_viewer")

STATIC_DIR = Path(__file__).with_name("viewer")
STATIC_FILES = {
    "/": ("index.html", "text/html; charset=utf-8"),
    "/index.html": ("index.html", "text/html; charset=utf-8"),
    "/viewer.js": ("viewer.js", "text/javascript; charset=utf-8"),
    "/viewer.css": ("viewer.css", "text/css; charset=utf-8"),
}
WS_PATH = "/ws"

TARGET_POLL_SECS = 1.0
IDLE_POLL_SECS = 2.0
CDP_HTTP_TIMEOUT_SECS = 1.5
CDP_CALL_TIMEOUT_SECS = 5.0
CLIENT_SEND_TIMEOUT_SECS = 10.0
INPUT_QUEUE_SIZE = 256
FOCUS_PROBE_DELAY_SECS = 0.15
MAX_TEXT_CHARS = 2000
# An IME composition is the word or syllable being typed, not a paste.
MAX_COMPOSITION_CHARS = 256
MAX_CLIENT_MESSAGE_BYTES = 64 * 1024
JPEG_QUALITY = 60
MAX_FRAME_EDGE_PX = 1920
# Auto fit: pages wider than the viewer are laid out at their content width and
# shrunk to fit, down to this scale.
MIN_FIT_SCALE = 0.5
FIT_TOLERANCE_PX = 4
FIT_POLL_SECS = 2.0
CONTENT_WIDTH_PROBE = (
    "Math.max(document.documentElement.scrollWidth,"
    " document.body ? document.body.scrollWidth : 0)"
)

HIDDEN_URL_PREFIXES = (
    "devtools://",
    "chrome://",
    "chrome-extension://",
    "chrome-untrusted://",
)

# Named keys the viewer may send, with Windows virtual key codes.
NAMED_KEYS: dict[str, tuple[str, int, str | None]] = {
    "Backspace": ("Backspace", 8, None),
    "Tab": ("Tab", 9, None),
    "Enter": ("Enter", 13, "\r"),
    "Escape": ("Escape", 27, None),
    "PageUp": ("PageUp", 33, None),
    "PageDown": ("PageDown", 34, None),
    "End": ("End", 35, None),
    "Home": ("Home", 36, None),
    "ArrowLeft": ("ArrowLeft", 37, None),
    "ArrowUp": ("ArrowUp", 38, None),
    "ArrowRight": ("ArrowRight", 39, None),
    "ArrowDown": ("ArrowDown", 40, None),
    "Delete": ("Delete", 46, None),
}
# Copy, cut and paste stay local: the remote clipboard is not the user's.
SHORTCUT_LETTERS = frozenset("ayz")
MODIFIER_MASK = 1 | 2 | 4 | 8  # Alt, Ctrl, Meta, Shift
MOUSE_TYPES = frozenset({"mousePressed", "mouseReleased", "mouseMoved"})
MOUSE_BUTTONS = frozenset({"none", "left", "middle", "right"})
TOUCH_TYPES = frozenset({"touchStart", "touchMove", "touchEnd", "touchCancel"})
MAX_TOUCH_POINTS = 5

FIELDS_POLL_SECS = 0.7
MAX_FIELDS = 24
# Visible, topmost text fields in viewport CSS pixels. The viewer lays real
# <input> elements over them so a tap raises the phone keyboard (iOS ignores
# focus() called from a canvas tap).
FIELDS_PROBE = r"""
(() => {
  const selector = 'input:not([type=hidden]):not([type=checkbox]):not([type=radio])' +
    ':not([type=button]):not([type=submit]):not([type=image]):not([type=reset])' +
    ':not([type=file]):not([type=range]):not([type=color]),textarea,[contenteditable=""],[contenteditable=true]';
  const out = [];
  for (const el of document.querySelectorAll(selector)) {
    if (el.disabled || el.readOnly) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 4 || r.height < 4 || r.bottom <= 0 || r.right <= 0 || r.top >= innerHeight || r.left >= innerWidth) continue;
    const cx = Math.min(Math.max(r.left + r.width / 2, 0), innerWidth - 1);
    const cy = Math.min(Math.max(r.top + r.height / 2, 0), innerHeight - 1);
    const top = document.elementFromPoint(cx, cy);
    if (!top || !(top === el || el.contains(top) || top.contains(el) || (top.tagName === "LABEL" && top.control === el))) continue;
    out.push([Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)]);
    if (out.length >= 24) break;
  }
  return out;
})()
"""

FOCUS_PROBE = r"""
(() => {
  let el = document.activeElement;
  while (el && el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement;
  if (el && el.tagName === "IFRAME") {
    try {
      const inner = el.contentDocument && el.contentDocument.activeElement;
      if (!inner) return { editable: "unknown" };
      el = inner;
    } catch (_) {
      return { editable: "unknown" };
    }
  }
  if (!el || el === document.body) return { editable: false };
  const nonText = ["button", "submit", "checkbox", "radio", "file", "image", "reset", "range", "color", "hidden"];
  const editable = el.isContentEditable || el.tagName === "TEXTAREA" ||
    (el.tagName === "INPUT" && !nonText.includes((el.type || "").toLowerCase()));
  const r = el.getBoundingClientRect();
  return {
    editable,
    type: (el.type || "").toLowerCase(),
    autocomplete: (el.getAttribute("autocomplete") || "").toLowerCase(),
    inputmode: (el.getAttribute("inputmode") || "").toLowerCase(),
    left: r.left,
    top: r.top,
    width: r.width,
    bottom: r.bottom,
  };
})()
"""


class InputError(ValueError):
    pass


def visible_pages(targets: list[dict[str, Any]]) -> list[dict[str, Any]]:
    pages = []
    for target in targets:
        url = str(target.get("url", ""))
        if target.get("type") != "page" or not target.get("webSocketDebuggerUrl"):
            continue
        if url == "about:blank" or url.startswith(HIDDEN_URL_PREFIXES):
            continue
        pages.append(target)
    return pages


def pick_target(
    targets: list[dict[str, Any]],
    current_id: str | None,
    known_ids: set[str],
) -> dict[str, Any] | None:
    """Choose the tab to show.

    A page that was not seen before (a popup or the login tab opening) wins,
    because the user has to act there. Otherwise keep the current tab, and
    fall back to the first visible page when the current one closed.
    """
    pages = visible_pages(targets)
    if not pages:
        return None
    fresh = [page for page in pages if page["id"] not in known_ids]
    if fresh and known_ids:
        return fresh[0]
    for page in pages:
        if page["id"] == current_id:
            return page
    return pages[0]


def _number(value: Any, low: float, high: float) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise InputError("number expected")
    if not math.isfinite(value):
        raise InputError("finite number expected")
    return min(max(float(value), low), high)


def _modifiers(message: dict[str, Any]) -> int:
    value = message.get("modifiers", 0)
    if isinstance(value, bool) or not isinstance(value, int):
        raise InputError("modifiers must be an integer")
    return value & MODIFIER_MASK


def emulation_for(
    message: dict[str, Any], content_width: int | None = None
) -> dict[str, Any]:
    """CDP emulation for a viewer screen.

    ``width``/``height`` are the viewer's CSS pixels. With ``content_width``
    wider than that, the page is laid out at the content width and the device
    scale shrinks so the frame still matches the viewer's pixels.
    """
    width = round(_number(message.get("width"), 240, 2560))
    height = round(_number(message.get("height"), 240, 2560))
    dpr = round(_number(message.get("dpr", 1), 1, 2), 2)
    mobile = bool(message.get("mobile"))
    touch = bool(message.get("touch"))
    fit = 1.0
    if content_width is not None and content_width > width:
        fit = max(MIN_FIT_SCALE, width / content_width)
    layout_width = round(width / fit)
    layout_height = round(height / fit)
    device_scale = round(dpr * fit, 3)
    frame_width = layout_width * device_scale
    frame_height = layout_height * device_scale
    frame_cap = min(1.0, MAX_FRAME_EDGE_PX / max(frame_width, frame_height))
    return {
        "fit": round(fit, 3),
        "metrics": {
            "width": layout_width,
            "height": layout_height,
            "deviceScaleFactor": device_scale,
            "mobile": mobile,
            "screenWidth": layout_width,
            "screenHeight": layout_height,
        },
        "touch": {"enabled": touch, "maxTouchPoints": MAX_TOUCH_POINTS if touch else 1},
        "screencast": {
            "format": "jpeg",
            "quality": JPEG_QUALITY,
            "maxWidth": max(1, round(frame_width * frame_cap)),
            "maxHeight": max(1, round(frame_height * frame_cap)),
            "everyNthFrame": 1,
        },
    }


def key_events(key: str, modifiers: int) -> list[tuple[str, dict[str, Any]]]:
    if key in NAMED_KEYS:
        code, virtual_key, text = NAMED_KEYS[key]
    elif len(key) == 1 and key.lower() in SHORTCUT_LETTERS and modifiers & (2 | 4):
        # The remote browser runs on Linux, where shortcuts use Ctrl.
        modifiers = (modifiers & ~4) | 2
        code, virtual_key, text = f"Key{key.upper()}", ord(key.upper()), None
        key = key.lower()
    else:
        raise InputError("key not allowed")
    base = {
        "key": key,
        "code": code,
        "windowsVirtualKeyCode": virtual_key,
        "nativeVirtualKeyCode": virtual_key,
        "modifiers": modifiers,
    }
    down: dict[str, Any] = {"type": "keyDown" if text else "rawKeyDown", **base}
    if text:
        down["text"] = text
        down["unmodifiedText"] = text
    return [
        ("Input.dispatchKeyEvent", down),
        ("Input.dispatchKeyEvent", {"type": "keyUp", **base}),
    ]


def input_commands(message: dict[str, Any]) -> list[tuple[str, dict[str, Any]]]:
    """Translate one viewer message into CDP commands. Rejects anything else."""
    kind = message.get("t")
    if kind == "mouse":
        event_type = message.get("type")
        button = message.get("button", "none")
        if event_type not in MOUSE_TYPES or button not in MOUSE_BUTTONS:
            raise InputError("bad mouse event")
        params: dict[str, Any] = {
            "type": event_type,
            "x": _number(message.get("x"), 0, 10_000),
            "y": _number(message.get("y"), 0, 10_000),
            "button": button,
            "buttons": int(_number(message.get("buttons", 0), 0, 31)),
            "modifiers": _modifiers(message),
        }
        if event_type != "mouseMoved":
            params["clickCount"] = int(_number(message.get("clickCount", 1), 0, 3))
        return [("Input.dispatchMouseEvent", params)]
    if kind == "wheel":
        return [
            (
                "Input.dispatchMouseEvent",
                {
                    "type": "mouseWheel",
                    "x": _number(message.get("x"), 0, 10_000),
                    "y": _number(message.get("y"), 0, 10_000),
                    "deltaX": _number(message.get("dx", 0), -10_000, 10_000),
                    "deltaY": _number(message.get("dy", 0), -10_000, 10_000),
                    "modifiers": _modifiers(message),
                },
            )
        ]
    if kind == "touch":
        event_type = message.get("type")
        points = message.get("points", [])
        if event_type not in TOUCH_TYPES or not isinstance(points, list):
            raise InputError("bad touch event")
        if len(points) > MAX_TOUCH_POINTS:
            raise InputError("too many touch points")
        # CDP: touchEnd and touchCancel carry no points; start and move need one.
        if event_type in ("touchEnd", "touchCancel"):
            points = []
        elif not points:
            raise InputError("touch start or move needs a point")
        touch_points = []
        for point in points:
            if not isinstance(point, dict):
                raise InputError("bad touch point")
            touch_points.append(
                {
                    "x": _number(point.get("x"), 0, 10_000),
                    "y": _number(point.get("y"), 0, 10_000),
                    "id": int(_number(point.get("id", 0), 0, 1_000_000)),
                    "radiusX": 1,
                    "radiusY": 1,
                    "force": 1,
                }
            )
        return [
            (
                "Input.dispatchTouchEvent",
                {"type": event_type, "touchPoints": touch_points, "modifiers": 0},
            )
        ]
    if kind == "text":
        text = message.get("text")
        if not isinstance(text, str) or not text or len(text) > MAX_TEXT_CHARS:
            raise InputError("bad text")
        return [("Input.insertText", {"text": text})]
    if kind == "ime":
        # The phone's IME composes locally; the remote field shows the
        # uncommitted text as its own composition (Korean ㅎ → 하 → 한), and a
        # later "text" commits it. Empty text cancels the composition.
        text = message.get("text")
        if not isinstance(text, str) or len(text) > MAX_COMPOSITION_CHARS:
            raise InputError("bad composition")
        end = len(text.encode("utf-16-le")) // 2
        return [
            (
                "Input.imeSetComposition",
                {"text": text, "selectionStart": end, "selectionEnd": end},
            )
        ]
    if kind == "key":
        key = message.get("key")
        if not isinstance(key, str):
            raise InputError("bad key")
        repeat = int(_number(message.get("repeat", 1), 1, 64))
        return key_events(key, _modifiers(message)) * repeat
    if kind == "nav":
        action = message.get("action")
        if action == "back":
            return [("Runtime.evaluate", {"expression": "history.back()"})]
        if action == "reload":
            return [("Page.reload", {})]
        raise InputError("bad navigation")
    raise InputError("unknown message")


def encode_frame(header: dict[str, Any], jpeg: bytes) -> bytes:
    encoded = json.dumps(header, separators=(",", ":")).encode()
    return struct.pack(">I", len(encoded)) + encoded + jpeg


def normalize_origin(value: str | None) -> str | None:
    """``scheme://host:port`` with the default port filled in, or None."""
    if not value:
        return None
    parts = urlsplit(value.strip())
    if parts.scheme not in ("http", "https") or not parts.hostname:
        return None
    try:
        port = parts.port or (443 if parts.scheme == "https" else 80)
    except ValueError:
        return None
    return f"{parts.scheme}://{parts.hostname.lower()}:{port}"


def origin_allowed(
    origin: str | None, allowed: frozenset[str], host: str | None
) -> bool:
    """Check a WebSocket handshake Origin (browsers always send it).

    With ``allowed`` configured (VIEWER_ALLOWED_ORIGINS, the public viewer
    origin) the scheme, host and port must match exactly. Without it the
    origin's host and port must equal the Host header the proxy forwarded.
    """
    normalized = normalize_origin(origin)
    if normalized is None:
        return False
    if allowed:
        return normalized in allowed
    if not host:
        return False
    scheme = normalized.split("://", 1)[0]
    return normalize_origin(f"{scheme}://{host.strip()}") == normalized


def parse_allowed_origins(value: str | None) -> frozenset[str]:
    origins = set()
    for item in (value or "").split(","):
        normalized = normalize_origin(item)
        if normalized:
            origins.add(normalized)
    return frozenset(origins)


def list_targets_blocking(cdp_address: tuple[str, int]) -> list[dict[str, Any]] | None:
    url = f"http://{cdp_address[0]}:{cdp_address[1]}/json/list"
    try:
        with urllib.request.urlopen(url, timeout=CDP_HTTP_TIMEOUT_SECS) as response:
            data = json.loads(response.read())
    except (OSError, urllib.error.URLError, ValueError):
        return None
    return data if isinstance(data, list) else None


class CdpPage:
    """One CDP WebSocket attached to a page target."""

    def __init__(
        self, websocket: Any, on_event: Callable[[str, dict[str, Any]], None]
    ) -> None:
        self._ws = websocket
        self._on_event = on_event
        self._next_id = 0
        self._pending: dict[int, asyncio.Future[dict[str, Any]]] = {}
        self.closed = asyncio.Event()
        self._reader = asyncio.create_task(self._read())

    async def _read(self) -> None:
        try:
            async for raw in self._ws:
                message = json.loads(raw)
                if "id" in message:
                    future = self._pending.pop(message["id"], None)
                    if future is not None and not future.done():
                        future.set_result(message)
                elif "method" in message:
                    self._on_event(message["method"], message.get("params", {}))
        except Exception:  # any CDP failure ends this attachment
            log.debug("CDP attachment ended", exc_info=True)
        finally:
            self.closed.set()
            for future in self._pending.values():
                if not future.done():
                    future.set_exception(ConnectionError("CDP connection closed"))
            self._pending.clear()

    async def call(
        self, method: str, params: dict[str, Any] | None = None
    ) -> dict[str, Any]:
        if self.closed.is_set():
            raise ConnectionError("CDP connection closed")
        self._next_id += 1
        command_id = self._next_id
        future: asyncio.Future[dict[str, Any]] = (
            asyncio.get_running_loop().create_future()
        )
        self._pending[command_id] = future
        try:
            # One deadline covers the send and the reply.
            async with asyncio.timeout(CDP_CALL_TIMEOUT_SECS):
                await self._ws.send(
                    json.dumps(
                        {"id": command_id, "method": method, "params": params or {}}
                    )
                )
                reply = await future
        finally:
            self._pending.pop(command_id, None)
        if "error" in reply:
            raise ConnectionError(f"{method}: {reply['error'].get('message', 'error')}")
        return reply.get("result", {})

    async def close(self) -> None:
        self._reader.cancel()
        await self._ws.close()


class ViewerRegistry:
    """Only the most recently opened viewer drives the browser.

    Emulation (screen size, touch) applies to the whole tab, so two viewers
    would keep overriding each other. A newer viewer takes over and the older
    one shows a "take back" prompt.
    """

    def __init__(self) -> None:
        self.owner: ViewerSession | None = None

    def claim(self, session: ViewerSession) -> None:
        previous, self.owner = self.owner, session
        if previous is not None and previous is not session:
            previous.wake()

    def release(self, session: ViewerSession) -> None:
        if self.owner is session:
            self.owner = None


class ViewerSession:
    def __init__(
        self,
        client: Any,
        cdp_address: tuple[str, int],
        registry: ViewerRegistry,
    ) -> None:
        self._client = client
        self._cdp_address = cdp_address
        self._registry = registry
        self._viewport: dict[str, Any] | None = None
        self._page: CdpPage | None = None
        self._target_id: str | None = None
        self._known_ids: set[str] = set()
        # Bumped on every attach. Frames carry it, and input stamped with an
        # older generation was aimed at a page that is no longer shown.
        self._generation = 0
        self._frame_slot: dict[str, Any] | None = None
        self._frame_ready = asyncio.Event()
        self._frame_task: asyncio.Task[None] | None = None
        self._inputs: asyncio.Queue[tuple[int, str, dict[str, Any]]] = asyncio.Queue(
            INPUT_QUEUE_SIZE
        )
        self._focus_task: asyncio.Task[None] | None = None
        # Content width the page needs in auto-fit mode (None: fits the viewer).
        self._content_width: int | None = None
        self._fit_lock = asyncio.Lock()
        self._fit_task: asyncio.Task[None] | None = None
        self._fields_task: asyncio.Task[None] | None = None
        self._last_fields: str | None = None
        self._wake = asyncio.Event()
        self._last_status: str | None = None
        self._last_tabs: str | None = None
        self._requested_id: str | None = None

    def wake(self) -> None:
        self._wake.set()

    async def run(self) -> None:
        manager = asyncio.create_task(self._manage_target())
        inputs = asyncio.create_task(self._drain_inputs())
        try:
            async for raw in self._client:
                if isinstance(raw, bytes) or len(raw) > MAX_CLIENT_MESSAGE_BYTES:
                    continue
                try:
                    message = json.loads(raw)
                except ValueError:
                    continue
                if isinstance(message, dict):
                    await self._handle_client(message)
        finally:
            manager.cancel()
            inputs.cancel()
            self._registry.release(self)
            await self._detach()

    async def _send_json(self, payload: dict[str, Any]) -> None:
        try:
            async with asyncio.timeout(CLIENT_SEND_TIMEOUT_SECS):
                await self._client.send(json.dumps(payload, ensure_ascii=False))
        except Exception:  # client went away or stalled; run() ends on its own
            log.debug("viewer send failed", exc_info=True)

    async def _status(self, state: str) -> None:
        if state != self._last_status:
            self._last_status = state
            await self._send_json({"t": "status", "state": state})

    async def _handle_client(self, message: dict[str, Any]) -> None:
        kind = message.get("t")
        if kind == "viewport":
            try:
                emulation_for(message)
            except InputError:
                return
            previous = self._viewport
            if (
                previous is None
                or previous.get("width") != message.get("width")
                or not message.get("fit")
            ):
                self._content_width = None
            self._viewport = message
            # Opening the page or tapping "continue here" takes over; automatic
            # reconnects and resizes only take a browser nobody is driving.
            if message.get("claim") is True or self._registry.owner is None:
                self._registry.claim(self)
            if self._page is not None:
                try:
                    await self._apply_viewport()
                except (TimeoutError, ConnectionError):
                    await self._detach()
                else:
                    self._schedule_refit(reset=False)
            self._wake.set()
            return
        if kind == "tab":
            target_id = message.get("id")
            if isinstance(target_id, str):
                self._requested_id = target_id
                self._wake.set()
            return
        if self._page is None or message.get("g") != self._generation:
            return
        try:
            commands = input_commands(message)
        except InputError:
            return
        for method, params in commands:
            # Waiting here when the queue is full pushes back on the client
            # instead of piling up work for a slow browser.
            await self._inputs.put((self._generation, method, params))
        ends_gesture = (
            (kind == "mouse" and message.get("type") == "mouseReleased")
            or (kind == "touch" and message.get("type") in ("touchEnd", "touchCancel"))
            or (kind == "key" and message.get("key") in ("Tab", "Enter"))
        )
        if ends_gesture:
            self._schedule_focus_probe()

    async def _drain_inputs(self) -> None:
        # One command at a time keeps input order and bounds outstanding work.
        while True:
            generation, method, params = await self._inputs.get()
            page = self._page
            if page is None or generation != self._generation:
                continue
            try:
                await page.call(method, params)
            except (TimeoutError, ConnectionError):
                log.debug("input %s dropped", method, exc_info=True)

    def _schedule_focus_probe(self) -> None:
        if self._focus_task is not None:
            self._focus_task.cancel()
        self._focus_task = asyncio.create_task(self._probe_focus())

    async def _probe_focus(self) -> None:
        await asyncio.sleep(FOCUS_PROBE_DELAY_SECS)
        page = self._page
        if page is None:
            return
        try:
            result = await page.call(
                "Runtime.evaluate", {"expression": FOCUS_PROBE, "returnByValue": True}
            )
        except (TimeoutError, ConnectionError):
            return
        value = result.get("result", {}).get("value")
        if isinstance(value, dict):
            await self._send_json({"t": "focus", **value})

    async def _manage_target(self) -> None:
        while True:
            try:
                await self._refresh_target()
            except asyncio.CancelledError:
                raise
            except Exception:  # keep polling; the next round retries
                log.warning("viewer target refresh failed", exc_info=True)
                await self._detach()
                await self._sleep(IDLE_POLL_SECS)

    async def _refresh_target(self) -> None:
        if self._registry.owner is not self:
            await self._detach()
            await self._status("taken" if self._viewport else "connecting")
            await self._sleep(IDLE_POLL_SECS)
            return
        targets = await asyncio.to_thread(list_targets_blocking, self._cdp_address)
        if targets is None:
            await self._detach()
            await self._status("no-browser")
            await self._sleep(IDLE_POLL_SECS)
            return
        await self._send_tabs(targets)
        current = (
            self._target_id if self._page and not self._page.closed.is_set() else None
        )
        pages = visible_pages(targets)
        requested, self._requested_id = self._requested_id, None
        target = next((page for page in pages if page["id"] == requested), None)
        if target is None:
            target = pick_target(targets, current, self._known_ids)
        # Only pages that were shown count as known, so a popup that started
        # as about:blank still wins once it navigates.
        self._known_ids = {str(page["id"]) for page in pages}
        if target is None:
            await self._detach()
            await self._status("no-login")
        elif target["id"] != current and self._viewport is not None:
            await self._attach(target)
        await self._sleep(TARGET_POLL_SECS)

    async def _sleep(self, seconds: float) -> None:
        self._wake.clear()
        try:
            await asyncio.wait_for(self._wake.wait(), seconds)
        except TimeoutError:
            pass

    async def _send_tabs(self, targets: list[dict[str, Any]]) -> None:
        tabs = [
            {
                "id": page["id"],
                "title": str(page.get("title", ""))[:80],
                "url": str(page.get("url", ""))[:200],
            }
            for page in visible_pages(targets)
        ]
        encoded = json.dumps(
            {"tabs": tabs, "active": self._target_id}, ensure_ascii=False
        )
        if encoded != self._last_tabs:
            self._last_tabs = encoded
            await self._send_json(
                {"t": "tabs", "items": tabs, "active": self._target_id}
            )

    async def _attach(self, target: dict[str, Any]) -> None:
        import websockets

        await self._detach()
        try:
            websocket = await websockets.connect(
                target["webSocketDebuggerUrl"],
                max_size=None,
                ping_interval=None,
                open_timeout=CDP_CALL_TIMEOUT_SECS,
            )
        except (OSError, TimeoutError, websockets.exceptions.WebSocketException):
            await self._status("no-login")
            return
        self._generation += 1
        generation = self._generation
        self._page = CdpPage(
            websocket,
            lambda method, params: self._on_cdp_event(generation, method, params),
        )
        self._target_id = target["id"]
        self._frame_task = asyncio.create_task(self._forward_frames(generation))
        self._content_width = None
        try:
            await self._page.call("Page.enable")
            # Chromium does not paint background tabs, so a tab chosen from the
            # menu (or an opener behind its popup) would stream no frames.
            await self._page.call("Page.bringToFront")
            await self._apply_viewport()
        except (TimeoutError, ConnectionError):
            await self._detach()
            return
        self._fit_task = asyncio.create_task(self._watch_fit(generation))
        self._last_fields = None
        self._fields_task = asyncio.create_task(self._watch_fields(generation))
        self._schedule_refit(reset=False)
        self._last_tabs = None
        await self._status("live")

    async def _apply_viewport(self) -> None:
        page = self._page
        if page is None or self._viewport is None:
            return
        auto = bool(self._viewport.get("fit"))
        emulation = emulation_for(self._viewport, self._content_width if auto else None)
        await page.call("Page.stopScreencast")
        await page.call("Emulation.setDeviceMetricsOverride", emulation["metrics"])
        await page.call("Emulation.setTouchEmulationEnabled", emulation["touch"])
        await page.call("Page.startScreencast", emulation["screencast"])
        if auto:
            await self._send_json({"t": "fit", "scale": emulation["fit"]})

    async def _watch_fields(self, generation: int) -> None:
        while generation == self._generation:
            await self._send_fields(generation)
            await asyncio.sleep(FIELDS_POLL_SECS)

    async def _send_fields(self, generation: int) -> None:
        page = self._page
        if page is None:
            return
        try:
            result = await page.call(
                "Runtime.evaluate", {"expression": FIELDS_PROBE, "returnByValue": True}
            )
        except (TimeoutError, ConnectionError):
            return
        rects = result.get("result", {}).get("value")
        if not isinstance(rects, list):
            return
        clean = [
            [round(float(v)) for v in rect]
            for rect in rects[:MAX_FIELDS]
            if isinstance(rect, list)
            and len(rect) == 4
            and all(
                isinstance(v, (int, float)) and not isinstance(v, bool) for v in rect
            )
        ]
        encoded = json.dumps(clean)
        if encoded != self._last_fields and generation == self._generation:
            self._last_fields = encoded
            await self._send_json({"t": "fields", "g": generation, "rects": clean})

    def _schedule_refit(self, reset: bool) -> None:
        asyncio.create_task(self._refit(reset))

    async def _watch_fit(self, generation: int) -> None:
        # Single-page apps change width without a load event; poll cheaply.
        while generation == self._generation:
            await asyncio.sleep(FIT_POLL_SECS)
            await self._refit(reset=False)

    async def _refit(self, reset: bool) -> None:
        """Widen the layout when the page is wider than the viewer.

        ``reset`` (a new document) first returns to the viewer's own width, so
        a narrow page after a wide one is not left shrunk.
        """
        async with self._fit_lock:
            page = self._page
            viewport = self._viewport
            if page is None or viewport is None or not viewport.get("fit"):
                return
            try:
                if reset and self._content_width is not None:
                    self._content_width = None
                    await self._apply_viewport()
                result = await page.call(
                    "Runtime.evaluate",
                    {"expression": CONTENT_WIDTH_PROBE, "returnByValue": True},
                )
                measured = result.get("result", {}).get("value")
                if isinstance(measured, bool) or not isinstance(measured, (int, float)):
                    return
                viewer_width = round(_number(viewport.get("width"), 240, 2560))
                current = self._content_width or viewer_width
                if measured > current + FIT_TOLERANCE_PX:
                    self._content_width = min(
                        round(measured), round(viewer_width / MIN_FIT_SCALE)
                    )
                    await self._apply_viewport()
            except (TimeoutError, ConnectionError):
                log.debug("fit refresh failed", exc_info=True)

    async def _detach(self) -> None:
        page, self._page = self._page, None
        self._target_id = None
        self._frame_slot = None
        if self._frame_task is not None:
            self._frame_task.cancel()
            self._frame_task = None
        if self._fit_task is not None:
            self._fit_task.cancel()
            self._fit_task = None
        if self._fields_task is not None:
            self._fields_task.cancel()
            self._fields_task = None
        if page is not None:
            try:
                await page.close()
            except Exception:  # closing a dead socket is fine
                log.debug("CDP close failed", exc_info=True)

    def _on_cdp_event(
        self, generation: int, method: str, params: dict[str, Any]
    ) -> None:
        if generation != self._generation:
            return
        if method == "Page.screencastFrame":
            dropped, self._frame_slot = self._frame_slot, params
            if dropped is not None:
                # Superseded before it was sent; release it so Chromium keeps
                # producing frames.
                self._ack_frame(dropped)
            self._frame_ready.set()
        elif method == "Page.loadEventFired" or (
            method == "Page.frameNavigated"
            and not params.get("frame", {}).get("parentId")
        ):
            # New document: measure again from the viewer's own width.
            self._schedule_refit(reset=True)
        elif method in ("Inspector.detached", "Inspector.targetCrashed"):
            self._wake.set()

    def _ack_frame(self, params: dict[str, Any]) -> None:
        page = self._page
        session_id = params.get("sessionId")
        if page is None or session_id is None:
            return
        asyncio.create_task(self._ack(page, session_id))

    async def _ack(self, page: CdpPage, session_id: int) -> None:
        try:
            await page.call("Page.screencastFrameAck", {"sessionId": session_id})
        except (TimeoutError, ConnectionError):
            pass

    async def _forward_frames(self, generation: int) -> None:
        import base64

        # One frame in flight per viewer: the next frame is acknowledged only
        # after the previous one reached the viewer's socket, so a slow link
        # lowers the frame rate instead of queueing frames.
        while True:
            await self._frame_ready.wait()
            self._frame_ready.clear()
            params, self._frame_slot = self._frame_slot, None
            if params is None or generation != self._generation:
                continue
            metadata = params.get("metadata", {})
            try:
                jpeg = base64.b64decode(params.get("data", ""))
            except ValueError:
                self._ack_frame(params)
                continue
            header = {
                "g": generation,
                "w": metadata.get("deviceWidth"),
                "h": metadata.get("deviceHeight"),
                "top": metadata.get("offsetTop", 0),
            }
            try:
                async with asyncio.timeout(CLIENT_SEND_TIMEOUT_SECS):
                    await self._client.send(encode_frame(header, jpeg))
            except Exception:  # stalled or gone viewer: stop streaming
                log.debug("frame send failed", exc_info=True)
                return
            self._ack_frame(params)


def _http_response(
    status: int, content_type: str, body: bytes
) -> tuple[Any, list[tuple[str, str]], bytes]:
    from http import HTTPStatus

    return (
        HTTPStatus(status),
        [
            ("Content-Type", content_type),
            ("Content-Length", str(len(body))),
            ("Cache-Control", "no-store"),
        ],
        body,
    )


async def _serve(
    host: str,
    port: int,
    cdp_address: tuple[str, int],
    allowed_origins: frozenset[str],
    on_ready: Callable[[], None],
) -> None:
    import websockets

    registry = ViewerRegistry()

    async def process_request(path: str, headers: Any) -> Any:
        route = urlsplit(path).path
        if route == WS_PATH:
            if not origin_allowed(
                headers.get("Origin"), allowed_origins, headers.get("Host")
            ):
                log.warning("viewer WebSocket rejected: origin not allowed")
                return _http_response(
                    403, "text/plain; charset=utf-8", b"origin not allowed"
                )
            return None
        entry = STATIC_FILES.get(route)
        if entry is None:
            return _http_response(404, "text/plain; charset=utf-8", b"not found")
        name, content_type = entry
        return _http_response(200, content_type, (STATIC_DIR / name).read_bytes())

    async def handler(client: Any, _path: str | None = None) -> None:
        await ViewerSession(client, cdp_address, registry).run()

    async with websockets.serve(
        handler,
        host,
        port,
        process_request=process_request,
        max_size=MAX_CLIENT_MESSAGE_BYTES,
        ping_interval=20,
        ping_timeout=20,
    ):
        on_ready()
        await asyncio.Future()


def serve_forever(
    host: str,
    port: int,
    cdp_address: tuple[str, int],
    allowed_origins: frozenset[str] = frozenset(),
    on_ready: Callable[[], None] = lambda: None,
) -> None:
    asyncio.run(_serve(host, port, cdp_address, allowed_origins, on_ready))
