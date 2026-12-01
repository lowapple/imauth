# /// script
# requires-python = ">=3.9"
# dependencies = ["pytest"]
# ///
"""Unit tests for scripts/chrome_viewer.py (no browser or websockets needed)."""

from __future__ import annotations

import asyncio
import importlib.util
import json
import struct
from pathlib import Path

import pytest

VIEWER_PATH = Path(__file__).with_name("chrome_viewer.py")


def load_viewer():
    spec = importlib.util.spec_from_file_location("chrome_viewer", VIEWER_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


viewer = load_viewer()


def page(
    target_id: str, url: str = "https://example.com/login", kind: str = "page"
) -> dict:
    return {
        "id": target_id,
        "type": kind,
        "url": url,
        "title": target_id,
        "webSocketDebuggerUrl": f"ws://127.0.0.1:9222/devtools/page/{target_id}",
    }


def test_given_blank_and_internal_tabs_when_picking_then_nothing_is_shown() -> None:
    targets = [
        page("blank", "about:blank"),
        page("settings", "chrome://settings"),
        page("worker", kind="service_worker"),
    ]
    assert viewer.pick_target(targets, None, set()) is None


def test_given_login_tab_when_first_connecting_then_it_is_shown() -> None:
    targets = [page("blank", "about:blank"), page("login")]
    assert viewer.pick_target(targets, None, set())["id"] == "login"


def test_given_popup_opened_when_polling_then_popup_wins() -> None:
    targets = [page("popup", "https://accounts.example.com/"), page("login")]
    picked = viewer.pick_target(targets, "login", {"login", "blank"})
    assert picked["id"] == "popup"


def test_given_current_tab_alive_when_polling_then_it_is_kept() -> None:
    targets = [page("other"), page("login")]
    picked = viewer.pick_target(targets, "login", {"other", "login"})
    assert picked["id"] == "login"


def test_given_current_tab_closed_when_polling_then_remaining_tab_is_shown() -> None:
    targets = [page("login")]
    picked = viewer.pick_target(targets, "popup", {"login", "popup"})
    assert picked["id"] == "login"


def test_given_phone_viewport_when_emulating_then_mobile_touch_metrics_are_set() -> (
    None
):
    emulation = viewer.emulation_for(
        {"width": 390, "height": 700, "dpr": 3, "mobile": True, "touch": True}
    )
    assert emulation["metrics"] == {
        "width": 390,
        "height": 700,
        "deviceScaleFactor": 2,
        "mobile": True,
        "screenWidth": 390,
        "screenHeight": 700,
    }
    assert emulation["touch"] == {"enabled": True, "maxTouchPoints": 5}
    assert emulation["screencast"]["maxWidth"] == 780
    assert emulation["screencast"]["format"] == "jpeg"


def test_given_large_desktop_viewport_when_emulating_then_frames_are_capped() -> None:
    emulation = viewer.emulation_for({"width": 2560, "height": 1400, "dpr": 2})
    assert emulation["metrics"]["mobile"] is False
    assert emulation["touch"]["enabled"] is False
    assert emulation["screencast"]["maxWidth"] <= viewer.MAX_FRAME_EDGE_PX


@pytest.mark.parametrize("width", [None, "390", float("nan"), True])
def test_given_bad_viewport_when_emulating_then_rejected(width: object) -> None:
    with pytest.raises(viewer.InputError):
        viewer.emulation_for({"width": width, "height": 700})


def test_given_text_when_translating_then_insert_text_is_used() -> None:
    assert viewer.input_commands({"t": "text", "text": "한글"}) == [
        ("Input.insertText", {"text": "한글"})
    ]


def test_given_composition_when_translating_then_caret_ends_after_it() -> None:
    assert viewer.input_commands({"t": "ime", "text": "한"}) == [
        (
            "Input.imeSetComposition",
            {"text": "한", "selectionStart": 1, "selectionEnd": 1},
        )
    ]
    # Offsets are UTF-16 code units: an emoji counts as two.
    params = viewer.input_commands({"t": "ime", "text": "a😀"})[0][1]
    assert params["selectionStart"] == params["selectionEnd"] == 3


def test_given_empty_composition_when_translating_then_it_cancels() -> None:
    assert viewer.input_commands({"t": "ime", "text": ""})[0][1]["text"] == ""


@pytest.mark.parametrize("text", [None, 5, "x" * 257])
def test_given_bad_composition_when_translating_then_rejected(text: object) -> None:
    with pytest.raises(viewer.InputError):
        viewer.input_commands({"t": "ime", "text": text})


def test_given_too_long_text_when_translating_then_rejected() -> None:
    with pytest.raises(viewer.InputError):
        viewer.input_commands({"t": "text", "text": "a" * (viewer.MAX_TEXT_CHARS + 1)})


def test_given_enter_when_translating_then_key_down_carries_carriage_return() -> None:
    down, up = viewer.input_commands({"t": "key", "key": "Enter"})
    assert down == (
        "Input.dispatchKeyEvent",
        {
            "type": "keyDown",
            "key": "Enter",
            "code": "Enter",
            "windowsVirtualKeyCode": 13,
            "nativeVirtualKeyCode": 13,
            "modifiers": 0,
            "text": "\r",
            "unmodifiedText": "\r",
        },
    )
    assert up[1]["type"] == "keyUp"


def test_given_backspace_repeat_when_translating_then_pairs_repeat() -> None:
    commands = viewer.input_commands({"t": "key", "key": "Backspace", "repeat": 3})
    assert [params["type"] for _, params in commands] == ["rawKeyDown", "keyUp"] * 3


def test_given_mac_select_all_when_translating_then_linux_ctrl_is_sent() -> None:
    down, _ = viewer.input_commands({"t": "key", "key": "a", "modifiers": 4})
    assert down[1]["modifiers"] == 2
    assert down[1]["code"] == "KeyA"


@pytest.mark.parametrize(
    "message",
    [
        {"t": "key", "key": "F12"},
        {"t": "key", "key": "a"},
        {"t": "key", "key": "v", "modifiers": 2},
        {"t": "mouse", "type": "mouseDragged", "x": 1, "y": 1},
        {"t": "touch", "type": "touchStart", "points": [{"x": 1, "y": 1}] * 6},
        {"t": "touch", "type": "touchMove", "points": []},
        {"t": "nav", "action": "javascript:alert(1)"},
        {"t": "eval", "expression": "1"},
    ],
)
def test_given_disallowed_input_when_translating_then_rejected(message: dict) -> None:
    with pytest.raises(viewer.InputError):
        viewer.input_commands(message)


@pytest.mark.parametrize("kind", ["touchEnd", "touchCancel"])
def test_given_touch_end_when_translating_then_no_points_are_sent(kind: str) -> None:
    # CDP: touchEnd and touchCancel must not contain touch points.
    [(method, params)] = viewer.input_commands(
        {"t": "touch", "type": kind, "points": [{"x": 1, "y": 1, "id": 0}]}
    )
    assert method == "Input.dispatchTouchEvent"
    assert params["touchPoints"] == []


def test_given_mouse_press_when_translating_then_click_count_is_kept() -> None:
    [(_, params)] = viewer.input_commands(
        {
            "t": "mouse",
            "type": "mousePressed",
            "x": 10,
            "y": 20,
            "button": "left",
            "buttons": 1,
            "clickCount": 2,
        }
    )
    assert params["clickCount"] == 2
    assert (params["x"], params["y"]) == (10.0, 20.0)


PUBLIC = viewer.parse_allowed_origins("https://imlinks.example.ts.net:8443")


@pytest.mark.parametrize(
    ("origin", "allowed", "host", "expected"),
    [
        ("https://imlinks.example.ts.net:8443", PUBLIC, "imauth-chrome-proxy", True),
        ("https://IMLINKS.example.ts.net:8443", PUBLIC, None, True),
        # Same host, other port or scheme: a different origin.
        (
            "https://imlinks.example.ts.net:8444",
            PUBLIC,
            "imlinks.example.ts.net:8444",
            False,
        ),
        ("http://imlinks.example.ts.net:8443", PUBLIC, None, False),
        ("https://evil.example", PUBLIC, "imlinks.example.ts.net:8443", False),
        ("null", PUBLIC, None, False),
        (None, PUBLIC, None, False),
        # No configured origin: compare with the forwarded Host, port included.
        ("http://127.0.0.1:6101", frozenset(), "127.0.0.1:6101", True),
        ("http://127.0.0.1:6102", frozenset(), "127.0.0.1:6101", False),
        ("https://viewer.example", frozenset(), "viewer.example", True),
        ("https://viewer.example", frozenset(), None, False),
    ],
)
def test_given_origin_when_checking_then_scheme_host_and_port_must_match(
    origin: str | None, allowed: frozenset, host: str | None, expected: bool
) -> None:
    assert viewer.origin_allowed(origin, allowed, host) is expected


def test_given_origin_list_when_parsing_then_default_ports_are_filled() -> None:
    assert viewer.parse_allowed_origins(
        "https://a.example, http://b.example:6101, nonsense"
    ) == frozenset({"https://a.example:443", "http://b.example:6101"})


def test_given_frame_when_encoding_then_header_length_prefixes_jpeg() -> None:
    encoded = viewer.encode_frame({"w": 390, "h": 700}, b"\xff\xd8jpeg")
    (length,) = struct.unpack(">I", encoded[:4])
    assert json.loads(encoded[4 : 4 + length]) == {"w": 390, "h": 700}
    assert encoded[4 + length :] == b"\xff\xd8jpeg"


# ---- session behaviour with fake CDP and client --------------------------


class FakePage:
    def __init__(self) -> None:
        self.calls: list[tuple[str, dict]] = []
        self.closed = asyncio.Event()

    async def call(self, method: str, params: dict | None = None) -> dict:
        self.calls.append((method, params or {}))
        return {}

    async def close(self) -> None:
        self.closed.set()


class FakeClient:
    def __init__(self) -> None:
        self.sent: list = []

    async def send(self, data) -> None:
        self.sent.append(data)


def session_with_page(generation: int = 1):
    session = viewer.ViewerSession(
        FakeClient(), ("127.0.0.1", 9222), viewer.ViewerRegistry()
    )
    page = FakePage()
    session._page = page
    session._generation = generation
    return session, page


def test_given_input_for_old_page_when_received_then_dropped() -> None:
    async def scenario() -> list:
        session, page = session_with_page(generation=2)
        drain = asyncio.create_task(session._drain_inputs())
        await session._handle_client({"t": "text", "text": "secret", "g": 1})
        await session._handle_client({"t": "text", "text": "ok", "g": 2})
        await asyncio.sleep(0.01)
        drain.cancel()
        return page.calls

    assert asyncio.run(scenario()) == [("Input.insertText", {"text": "ok"})]


def test_given_inputs_when_drained_then_order_is_kept() -> None:
    async def scenario() -> list:
        session, page = session_with_page()
        drain = asyncio.create_task(session._drain_inputs())
        for text in ("a", "b", "c"):
            await session._handle_client({"t": "text", "text": text, "g": 1})
        await asyncio.sleep(0.01)
        drain.cancel()
        return [params["text"] for _, params in page.calls]

    assert asyncio.run(scenario()) == ["a", "b", "c"]


def test_given_superseded_frame_when_new_frame_arrives_then_old_is_acked() -> None:
    async def scenario() -> tuple:
        session, page = session_with_page()
        session._on_cdp_event(1, "Page.screencastFrame", {"sessionId": 7, "data": ""})
        session._on_cdp_event(1, "Page.screencastFrame", {"sessionId": 8, "data": ""})
        await asyncio.sleep(0.01)
        return page.calls, session._frame_slot["sessionId"]

    calls, kept = asyncio.run(scenario())
    assert calls == [("Page.screencastFrameAck", {"sessionId": 7})]
    assert kept == 8


def test_given_frame_from_previous_page_when_received_then_ignored() -> None:
    async def scenario():
        session, _ = session_with_page(generation=3)
        session._on_cdp_event(2, "Page.screencastFrame", {"sessionId": 1, "data": ""})
        return session._frame_slot

    assert asyncio.run(scenario()) is None


def test_given_frame_when_forwarded_then_sent_with_generation_then_acked() -> None:
    async def scenario() -> tuple:
        session, page = session_with_page(generation=4)
        task = asyncio.create_task(session._forward_frames(4))
        session._on_cdp_event(
            4,
            "Page.screencastFrame",
            {
                "sessionId": 9,
                "data": "/9g=",
                "metadata": {"deviceWidth": 390, "deviceHeight": 700},
            },
        )
        await asyncio.sleep(0.01)
        task.cancel()
        return session._client.sent, page.calls

    sent, calls = asyncio.run(scenario())
    (length,) = struct.unpack(">I", sent[0][:4])
    assert json.loads(sent[0][4 : 4 + length])["g"] == 4
    assert calls == [("Page.screencastFrameAck", {"sessionId": 9})]


def test_given_second_viewer_when_it_claims_then_first_loses_ownership() -> None:
    async def scenario() -> tuple:
        registry = viewer.ViewerRegistry()
        first = viewer.ViewerSession(FakeClient(), ("127.0.0.1", 9222), registry)
        second = viewer.ViewerSession(FakeClient(), ("127.0.0.1", 9222), registry)
        viewport = {"t": "viewport", "width": 390, "height": 700, "claim": True}
        await first._handle_client(viewport)
        await second._handle_client(viewport)
        return registry.owner is second, first._wake.is_set()

    assert asyncio.run(scenario()) == (True, True)


def test_given_reconnecting_viewer_when_owner_exists_then_owner_is_kept() -> None:
    async def scenario() -> bool:
        registry = viewer.ViewerRegistry()
        opened = viewer.ViewerSession(FakeClient(), ("127.0.0.1", 9222), registry)
        stale = viewer.ViewerSession(FakeClient(), ("127.0.0.1", 9222), registry)
        await opened._handle_client(
            {"t": "viewport", "width": 390, "height": 700, "claim": True}
        )
        # A background tab reconnecting must not steal the browser.
        await stale._handle_client(
            {"t": "viewport", "width": 1000, "height": 700, "claim": False}
        )
        return registry.owner is opened

    assert asyncio.run(scenario())


def test_given_hung_cdp_call_when_it_times_out_then_pending_is_cleared(
    monkeypatch,
) -> None:
    class SilentSocket:
        async def send(self, _data) -> None:
            return None

        def __aiter__(self):
            return self

        async def __anext__(self):
            await asyncio.sleep(3600)

    async def scenario() -> int:
        monkeypatch.setattr(viewer, "CDP_CALL_TIMEOUT_SECS", 0.01)
        page = viewer.CdpPage(SilentSocket(), lambda *_: None)
        with pytest.raises(TimeoutError):
            await page.call("Page.enable")
        page._reader.cancel()
        return len(page._pending)

    assert asyncio.run(scenario()) == 0


# ---- auto fit --------------------------------------------------------------


def test_given_wide_content_when_emulating_then_layout_widens_and_scale_shrinks() -> (
    None
):
    emulation = viewer.emulation_for(
        {"width": 375, "height": 560, "dpr": 2, "mobile": True}, content_width=480
    )
    assert emulation["metrics"]["width"] == 480
    assert emulation["fit"] == pytest.approx(375 / 480, abs=0.001)
    # The frame keeps the viewer's pixel size.
    assert emulation["screencast"]["maxWidth"] == 750


def test_given_content_that_fits_when_emulating_then_nothing_changes() -> None:
    plain = viewer.emulation_for({"width": 375, "height": 560, "dpr": 2})
    fitted = viewer.emulation_for(
        {"width": 375, "height": 560, "dpr": 2}, content_width=375
    )
    assert plain == fitted
    assert plain["fit"] == 1.0


def test_given_very_wide_content_when_emulating_then_scale_stops_at_minimum() -> None:
    emulation = viewer.emulation_for({"width": 375, "height": 560}, content_width=3000)
    assert emulation["fit"] == viewer.MIN_FIT_SCALE
    assert emulation["metrics"]["width"] == 750


class MeasuringPage(FakePage):
    def __init__(self, widths: list[int]) -> None:
        super().__init__()
        self.widths = widths

    async def call(self, method: str, params: dict | None = None) -> dict:
        await super().call(method, params)
        if method == "Runtime.evaluate":
            return {"result": {"value": self.widths.pop(0)}}
        return {}


def fit_session(widths: list[int], fit: bool = True):
    session = viewer.ViewerSession(
        FakeClient(), ("127.0.0.1", 9222), viewer.ViewerRegistry()
    )
    page = MeasuringPage(widths)
    session._page = page
    session._viewport = {
        "t": "viewport",
        "width": 375,
        "height": 560,
        "dpr": 2,
        "fit": fit,
    }
    return session, page


def metrics_widths(page: FakePage) -> list[int]:
    return [
        p["width"] for m, p in page.calls if m == "Emulation.setDeviceMetricsOverride"
    ]


def test_given_wide_page_when_refit_then_layout_uses_content_width() -> None:
    async def scenario():
        session, page = fit_session([480])
        await session._refit(reset=False)
        return session._content_width, metrics_widths(page), session._client.sent

    content, widths, sent = asyncio.run(scenario())
    assert content == 480
    assert widths == [480]
    assert json.loads(sent[-1]) == {"t": "fit", "scale": round(375 / 480, 3)}


def test_given_new_narrow_document_when_refit_with_reset_then_viewer_width_returns() -> (
    None
):
    async def scenario():
        session, page = fit_session([375])
        session._content_width = 480
        await session._refit(reset=True)
        return session._content_width, metrics_widths(page)

    content, widths = asyncio.run(scenario())
    assert content is None
    assert widths == [375]


def test_given_page_that_fits_when_refit_then_no_emulation_change() -> None:
    async def scenario():
        session, page = fit_session([377])
        await session._refit(reset=False)
        return session._content_width, metrics_widths(page)

    assert asyncio.run(scenario()) == (None, [])


def test_given_manual_zoom_when_refit_then_page_is_not_measured() -> None:
    async def scenario():
        session, page = fit_session([900], fit=False)
        await session._refit(reset=False)
        return page.calls

    assert asyncio.run(scenario()) == []


# ---- field hotspots ----------------------------------------------------------


class FieldsPage(FakePage):
    def __init__(self, values: list) -> None:
        super().__init__()
        self.values = values

    async def call(self, method: str, params: dict | None = None) -> dict:
        await super().call(method, params)
        return {"result": {"value": self.values.pop(0)}}


def test_given_field_rects_when_probed_then_sent_once_until_they_change() -> None:
    async def scenario():
        session = viewer.ViewerSession(
            FakeClient(), ("127.0.0.1", 9222), viewer.ViewerRegistry()
        )
        session._page = FieldsPage(
            [[[24, 230, 327, 40]], [[24, 230, 327, 40]], [[24, 300, 327, 40]]]
        )
        session._generation = 2
        for _ in range(3):
            await session._send_fields(2)
        return [json.loads(m) for m in session._client.sent]

    assert asyncio.run(scenario()) == [
        {"t": "fields", "g": 2, "rects": [[24, 230, 327, 40]]},
        {"t": "fields", "g": 2, "rects": [[24, 300, 327, 40]]},
    ]


def test_given_malformed_field_rects_when_probed_then_bad_entries_are_dropped() -> None:
    async def scenario():
        session = viewer.ViewerSession(
            FakeClient(), ("127.0.0.1", 9222), viewer.ViewerRegistry()
        )
        session._page = FieldsPage([[[1, 2, 3, 4], [1, 2], "x", [True, 1, 1, 1]]])
        session._generation = 1
        await session._send_fields(1)
        return json.loads(session._client.sent[0])["rects"]

    assert asyncio.run(scenario()) == [[1, 2, 3, 4]]
