"""CDP screencast viewer for user-driven logins.

Serves a small web page (scripts/viewer/) and one WebSocket per viewer tab.
Each WebSocket attaches its own CDP session to the login tab, emulates the
viewer's screen size and touch support, streams JPEG frames with
acknowledgement-based backpressure, and forwards pointer, touch, text and key
input. The viewer never starts the browser: it only reads targets from the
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
CLIENT_ACK_TIMEOUT_SECS = 2.0
FOCUS_PROBE_DELAY_SECS = 0.15
MAX_TEXT_CHARS = 2000
MAX_CLIENT_MESSAGE_BYTES = 64 * 1024
JPEG_QUALITY = 60
MAX_FRAME_EDGE_PX = 1920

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
SHORTCUT_LETTERS = frozenset("acvxyz")
MODIFIER_MASK = 1 | 2 | 4 | 8  # Alt, Ctrl, Meta, Shift
MOUSE_TYPES = frozenset({"mousePressed", "mouseReleased", "mouseMoved"})
MOUSE_BUTTONS = frozenset({"none", "left", "middle", "right"})
TOUCH_TYPES = frozenset({"touchStart", "touchMove", "touchEnd", "touchCancel"})
MAX_TOUCH_POINTS = 5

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
    top: r.top,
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


def emulation_for(message: dict[str, Any]) -> dict[str, Any]:
    width = round(_number(message.get("width"), 240, 2560))
    height = round(_number(message.get("height"), 240, 2560))
    scale = round(_number(message.get("dpr", 1), 1, 2), 2)
    mobile = bool(message.get("mobile"))
    touch = bool(message.get("touch"))
    frame_scale = min(scale, MAX_FRAME_EDGE_PX / max(width, height))
    return {
        "metrics": {
            "width": width,
            "height": height,
            "deviceScaleFactor": scale,
            "mobile": mobile,
            "screenWidth": width,
            "screenHeight": height,
        },
        "touch": {"enabled": touch, "maxTouchPoints": MAX_TOUCH_POINTS if touch else 1},
        "screencast": {
            "format": "jpeg",
            "quality": JPEG_QUALITY,
            "maxWidth": max(1, round(width * frame_scale)),
            "maxHeight": max(1, round(height * frame_scale)),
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


def origin_allowed(origin: str | None, *hosts: str | None) -> bool:
    """Browsers always send Origin on WebSocket handshakes; it must be this host.

    ``hosts`` are the Host header and, behind another reverse proxy (Tailscale
    serve), X-Forwarded-Host. A cross-site page cannot set either on a
    WebSocket handshake.
    """
    if not origin:
        return False
    origin_host = urlsplit(origin).hostname
    if origin_host is None:
        return False
    for host in hosts:
        if host and urlsplit(f"//{host.split(',')[0].strip()}").hostname == origin_host:
            return True
    return False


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
        await self._ws.send(
            json.dumps({"id": command_id, "method": method, "params": params or {}})
        )
        reply = await asyncio.wait_for(future, CDP_CALL_TIMEOUT_SECS)
        if "error" in reply:
            raise ConnectionError(f"{method}: {reply['error'].get('message', 'error')}")
        return reply.get("result", {})

    def send_nowait(self, method: str, params: dict[str, Any]) -> None:
        asyncio.create_task(self._fire(method, params))

    async def _fire(self, method: str, params: dict[str, Any]) -> None:
        try:
            await self.call(method, params)
        except (TimeoutError, ConnectionError):
            pass

    async def close(self) -> None:
        await self._ws.close()
        self._reader.cancel()


class ViewerSession:
    def __init__(self, client: Any, cdp_address: tuple[str, int]) -> None:
        self._client = client
        self._cdp_address = cdp_address
        self._viewport: dict[str, Any] | None = None
        self._page: CdpPage | None = None
        self._target_id: str | None = None
        self._known_ids: set[str] = set()
        self._ack_task: asyncio.Task[None] | None = None
        self._unacked_frame: int | None = None
        self._focus_task: asyncio.Task[None] | None = None
        self._wake = asyncio.Event()
        self._last_status: str | None = None
        self._last_tabs: str | None = None
        self._requested_id: str | None = None

    async def run(self) -> None:
        manager = asyncio.create_task(self._manage_target())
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
            await self._detach()

    async def _send_json(self, payload: dict[str, Any]) -> None:
        try:
            await self._client.send(json.dumps(payload, ensure_ascii=False))
        except Exception:  # client went away; run() ends on its own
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
            self._viewport = message
            if self._page is not None:
                await self._apply_viewport()
            self._wake.set()
            return
        if kind == "ack":
            self._acknowledge()
            return
        if kind == "tab":
            target_id = message.get("id")
            if isinstance(target_id, str):
                self._requested_id = target_id
                self._wake.set()
            return
        page = self._page
        if page is None:
            return
        try:
            commands = input_commands(message)
        except InputError:
            return
        for method, params in commands:
            page.send_nowait(method, params)
        ends_gesture = (
            (kind == "mouse" and message.get("type") == "mouseReleased")
            or (kind == "touch" and message.get("type") in ("touchEnd", "touchCancel"))
            or (kind == "key" and message.get("key") in ("Tab", "Enter"))
        )
        if ends_gesture:
            self._schedule_focus_probe()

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
            targets = await asyncio.to_thread(list_targets_blocking, self._cdp_address)
            if targets is None:
                await self._detach()
                await self._status("no-browser")
                await self._sleep(IDLE_POLL_SECS)
                continue
            await self._send_tabs(targets)
            current = (
                self._target_id
                if self._page and not self._page.closed.is_set()
                else None
            )
            requested = self._requested_id
            self._requested_id = None
            if requested and any(
                page["id"] == requested for page in visible_pages(targets)
            ):
                target = next(
                    page for page in visible_pages(targets) if page["id"] == requested
                )
            else:
                target = pick_target(targets, current, self._known_ids)
            self._known_ids = {str(t.get("id")) for t in targets}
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
                target["webSocketDebuggerUrl"], max_size=None, ping_interval=None
            )
        except (OSError, websockets.exceptions.WebSocketException):
            await self._status("no-login")
            return
        self._page = CdpPage(websocket, self._on_cdp_event)
        self._target_id = target["id"]
        try:
            await self._page.call("Page.enable")
            await self._apply_viewport()
        except (TimeoutError, ConnectionError):
            await self._detach()
            return
        self._last_tabs = None
        await self._status("live")

    async def _apply_viewport(self) -> None:
        page = self._page
        if page is None or self._viewport is None:
            return
        emulation = emulation_for(self._viewport)
        await page.call("Page.stopScreencast")
        await page.call("Emulation.setDeviceMetricsOverride", emulation["metrics"])
        await page.call("Emulation.setTouchEmulationEnabled", emulation["touch"])
        self._unacked_frame = None
        await page.call("Page.startScreencast", emulation["screencast"])

    async def _detach(self) -> None:
        page, self._page = self._page, None
        self._target_id = None
        self._unacked_frame = None
        if self._ack_task is not None:
            self._ack_task.cancel()
            self._ack_task = None
        if page is not None:
            try:
                await page.close()
            except Exception:  # closing a dead socket is fine
                log.debug("CDP close failed", exc_info=True)

    def _on_cdp_event(self, method: str, params: dict[str, Any]) -> None:
        if method == "Page.screencastFrame":
            asyncio.create_task(self._forward_frame(params))
        elif method in ("Inspector.detached", "Inspector.targetCrashed"):
            self._wake.set()

    async def _forward_frame(self, params: dict[str, Any]) -> None:
        import base64

        session_id = params.get("sessionId")
        metadata = params.get("metadata", {})
        try:
            jpeg = base64.b64decode(params.get("data", ""))
        except ValueError:
            return
        self._unacked_frame = session_id
        header = {
            "w": metadata.get("deviceWidth"),
            "h": metadata.get("deviceHeight"),
            "top": metadata.get("offsetTop", 0),
        }
        try:
            await self._client.send(encode_frame(header, jpeg))
        except Exception:  # noqa: BLE001
            return
        if self._ack_task is not None:
            self._ack_task.cancel()
        self._ack_task = asyncio.create_task(self._ack_after_timeout())

    async def _ack_after_timeout(self) -> None:
        # A viewer that dropped a frame must not freeze the stream.
        await asyncio.sleep(CLIENT_ACK_TIMEOUT_SECS)
        self._acknowledge()

    def _acknowledge(self) -> None:
        session_id, self._unacked_frame = self._unacked_frame, None
        if session_id is not None and self._page is not None:
            self._page.send_nowait("Page.screencastFrameAck", {"sessionId": session_id})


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


async def _serve(host: str, port: int, cdp_address: tuple[str, int]) -> None:
    import websockets

    async def process_request(path: str, headers: Any) -> Any:
        route = urlsplit(path).path
        if route == WS_PATH:
            if not origin_allowed(
                headers.get("Origin"),
                headers.get("Host"),
                headers.get("X-Forwarded-Host"),
            ):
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
        await ViewerSession(client, cdp_address).run()

    async with websockets.serve(
        handler,
        host,
        port,
        process_request=process_request,
        max_size=MAX_CLIENT_MESSAGE_BYTES,
        ping_interval=20,
        ping_timeout=20,
    ):
        await asyncio.Future()


def serve_forever(host: str, port: int, cdp_address: tuple[str, int]) -> None:
    asyncio.run(_serve(host, port, cdp_address))
