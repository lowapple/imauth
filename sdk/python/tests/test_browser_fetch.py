"""Browser fetch: request payloads, event conversion, and the CLI file write."""

from __future__ import annotations

from typing import TYPE_CHECKING
from unittest.mock import MagicMock, patch

from imauth import __main__ as cli
from imauth import client as client_module
from imauth._converters import fetch_event_from_proto, platform_to_proto
from imauth.client import ImauthClient
from imauth.models import FetchStatus, Platform
from imauth.v1 import browser_pb2, common_pb2

if TYPE_CHECKING:
    from pathlib import Path


def _client() -> ImauthClient:
    with patch.object(client_module.grpc, "insecure_channel", return_value=MagicMock()):
        return ImauthClient("test:1234", api_key="k")


def _events() -> list[browser_pb2.FetchEvent]:
    return [
        browser_pb2.FetchEvent(
            status=browser_pb2.FetchStatus.FETCH_STATUS_LOADING, message="Loading"
        ),
        browser_pb2.FetchEvent(
            status=browser_pb2.FetchStatus.FETCH_STATUS_CHALLENGE_REQUIRED,
            viewer_url="https://viewer.test/index.html",
        ),
        browser_pb2.FetchEvent(
            status=browser_pb2.FetchStatus.FETCH_STATUS_COMPLETED,
            final_url="https://cineaste.co.kr/bbs/download.php",
            http_status=200,
            content_type="application/zip",
            file_name="sub.zip",
            content=b"PK\x03\x04",
        ),
    ]


def test_cineaste_maps_to_its_proto_value() -> None:
    assert platform_to_proto(Platform.CINEASTE) == common_pb2.Platform.PLATFORM_CINEASTE


def test_completed_event_keeps_file_bytes() -> None:
    event = fetch_event_from_proto(_events()[2])
    assert event.status == FetchStatus.COMPLETED
    assert event.file_name == "sub.zip"
    assert event.content == b"PK\x03\x04"


def test_fetch_attachment_sends_the_request_and_yields_events() -> None:
    client = _client()
    stub = MagicMock()
    stub.FetchAttachment.return_value = iter(_events())
    with patch.object(
        client_module.browser_pb2_grpc, "BrowserServiceStub", return_value=stub
    ):
        events = list(
            client.fetch_attachment(
                Platform.CINEASTE,
                "https://cineaste.co.kr/bbs/download.php?no=0",
                referer_url="https://cineaste.co.kr/bbs/board.php?wr_id=1",
            )
        )

    request = stub.FetchAttachment.call_args.args[0]
    assert request.platform == common_pb2.Platform.PLATFORM_CINEASTE
    assert request.referer_url.endswith("wr_id=1")
    assert stub.FetchAttachment.call_args.kwargs["metadata"] == (
        ("authorization", "Bearer k"),
    )
    assert [e.status for e in events] == [
        FetchStatus.LOADING,
        FetchStatus.CHALLENGE_REQUIRED,
        FetchStatus.COMPLETED,
    ]
    assert events[1].viewer_url == "https://viewer.test/index.html"


def test_fetch_page_sends_platform_and_url() -> None:
    client = _client()
    stub = MagicMock()
    stub.FetchPage.return_value = iter(
        [
            browser_pb2.FetchEvent(
                status=browser_pb2.FetchStatus.FETCH_STATUS_COMPLETED,
                html="<html></html>",
                title="t",
            )
        ]
    )
    with patch.object(
        client_module.browser_pb2_grpc, "BrowserServiceStub", return_value=stub
    ):
        (page,) = list(client.fetch_page(Platform.NAVER, "https://blog.naver.com/x/1"))

    request = stub.FetchPage.call_args.args[0]
    assert request.platform == common_pb2.Platform.PLATFORM_NAVER
    assert request.url == "https://blog.naver.com/x/1"
    assert page.html == "<html></html>"


def test_cli_saves_the_attachment_under_its_base_name(tmp_path: Path) -> None:
    client = MagicMock()
    completed = fetch_event_from_proto(_events()[2])
    completed.file_name = "../escape.zip"
    client.fetch_attachment.return_value = iter([completed])
    args = MagicMock(
        platform="cineaste",
        url="https://cineaste.co.kr/bbs/download.php",
        referer=None,
        out_dir=str(tmp_path),
    )

    assert cli._cmd_fetch_attachment(client, args) == 0
    assert (tmp_path / "escape.zip").read_bytes() == b"PK\x03\x04"
