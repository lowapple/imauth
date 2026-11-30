# /// script
# requires-python = ">=3.9"
# dependencies = ["pytest"]
# ///
"""Unit tests for scripts/chrome_viewer.py (no browser or websockets needed)."""

from __future__ import annotations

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
        {"t": "mouse", "type": "mouseDragged", "x": 1, "y": 1},
        {"t": "touch", "type": "touchStart", "points": [{"x": 1, "y": 1}] * 6},
        {"t": "nav", "action": "javascript:alert(1)"},
        {"t": "eval", "expression": "1"},
    ],
)
def test_given_disallowed_input_when_translating_then_rejected(message: dict) -> None:
    with pytest.raises(viewer.InputError):
        viewer.input_commands(message)


def test_given_touch_end_when_translating_then_remaining_points_are_sent() -> None:
    [(method, params)] = viewer.input_commands(
        {"t": "touch", "type": "touchEnd", "points": []}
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


@pytest.mark.parametrize(
    ("origin", "host", "allowed"),
    [
        ("https://imlinks.example.ts.net:8443", "imlinks.example.ts.net", True),
        ("http://127.0.0.1:6101", "127.0.0.1:6101", True),
        ("https://evil.example", "imlinks.example.ts.net", False),
        (None, "imlinks.example.ts.net", False),
        ("https://imlinks.example.ts.net", None, False),
    ],
)
def test_given_origin_when_checking_then_only_same_host_passes(
    origin: str | None, host: str | None, allowed: bool
) -> None:
    assert viewer.origin_allowed(origin, host) is allowed


def test_given_outer_proxy_host_when_checking_then_forwarded_host_passes() -> None:
    assert viewer.origin_allowed(
        "https://imlinks.example.ts.net:8443",
        "imauth-chrome-proxy",
        "imlinks.example.ts.net:8443",
    )


def test_given_frame_when_encoding_then_header_length_prefixes_jpeg() -> None:
    encoded = viewer.encode_frame({"w": 390, "h": 700}, b"\xff\xd8jpeg")
    (length,) = struct.unpack(">I", encoded[:4])
    assert json.loads(encoded[4 : 4 + length]) == {"w": 390, "h": 700}
    assert encoded[4 + length :] == b"\xff\xd8jpeg"
