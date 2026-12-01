"""Browser fetch: request payloads, event conversion, and the CLI file write."""

from __future__ import annotations

import argparse
from typing import TYPE_CHECKING
from unittest.mock import MagicMock, patch

import grpc
import pytest

from imauth import __main__ as cli
from imauth._converters import (
    attachment_event_from_proto,
    page_event_from_proto,
    platform_to_proto,
)
from imauth.client import ImauthClient
from imauth.exceptions import ImauthError
from imauth.models import FetchEvent, FetchStatus, Platform
from imauth.v1 import browser_pb2, browser_pb2_grpc, common_pb2

if TYPE_CHECKING:
    from collections.abc import Iterator
    from pathlib import Path

CHALLENGE_VIEWER = "https://viewer.test/index.html"


def _attachment_events() -> list[browser_pb2.FetchAttachmentResponse]:
    return [
        browser_pb2.FetchAttachmentResponse(
            status=browser_pb2.FetchStatus.FETCH_STATUS_LOADING, message="Loading"
        ),
        browser_pb2.FetchAttachmentResponse(
            status=browser_pb2.FetchStatus.FETCH_STATUS_CHALLENGE_REQUIRED,
            viewer_url=CHALLENGE_VIEWER,
        ),
        browser_pb2.FetchAttachmentResponse(
            status=browser_pb2.FetchStatus.FETCH_STATUS_COMPLETED,
            final_url="https://cineaste.co.kr/bbs/download.php",
            http_status=200,
            content_type="application/zip",
            file_name="sub.zip",
            content=b"PK\x03\x04",
        ),
    ]


class _FakeBrowserStub:
    """Records requests and answers with canned response streams."""

    def __init__(self) -> None:
        self.page_requests: list[browser_pb2.FetchPageRequest] = []
        self.attachment_requests: list[browser_pb2.FetchAttachmentRequest] = []
        self.metadata: list[tuple[tuple[str, str], ...]] = []

    def FetchPage(  # noqa: N802 - gRPC method name
        self,
        request: browser_pb2.FetchPageRequest,
        metadata: tuple[tuple[str, str], ...],
    ) -> Iterator[browser_pb2.FetchPageResponse]:
        self.page_requests.append(request)
        self.metadata.append(metadata)
        return iter(
            [
                browser_pb2.FetchPageResponse(
                    status=browser_pb2.FetchStatus.FETCH_STATUS_COMPLETED,
                    html="<html></html>",
                    title="t",
                )
            ]
        )

    def FetchAttachment(  # noqa: N802 - gRPC method name
        self,
        request: browser_pb2.FetchAttachmentRequest,
        metadata: tuple[tuple[str, str], ...],
    ) -> Iterator[browser_pb2.FetchAttachmentResponse]:
        self.attachment_requests.append(request)
        self.metadata.append(metadata)
        return iter(_attachment_events())


def _client() -> ImauthClient:
    with patch.object(grpc, "insecure_channel", return_value=MagicMock()):
        return ImauthClient("test:1234", api_key="k")


def _stub_factory(stub: _FakeBrowserStub):
    def factory(_channel: object) -> _FakeBrowserStub:
        return stub

    return factory


def test_cineaste_maps_to_its_proto_value() -> None:
    assert platform_to_proto(Platform.CINEASTE) == common_pb2.Platform.PLATFORM_CINEASTE


def test_completed_attachment_keeps_file_bytes() -> None:
    event = attachment_event_from_proto(_attachment_events()[2])
    assert event.status == FetchStatus.COMPLETED
    assert event.file_name == "sub.zip"
    assert event.content == b"PK\x03\x04"


def test_unknown_fetch_status_is_an_error() -> None:
    with pytest.raises(ImauthError, match="unknown fetch status"):
        _ = page_event_from_proto(
            browser_pb2.FetchPageResponse(
                status=browser_pb2.FetchStatus.FETCH_STATUS_UNSPECIFIED
            )
        )


def test_completed_page_keeps_html() -> None:
    event = page_event_from_proto(
        browser_pb2.FetchPageResponse(
            status=browser_pb2.FetchStatus.FETCH_STATUS_COMPLETED,
            html="<p>x</p>",
            http_status=200,
        )
    )
    assert event.html == "<p>x</p>"
    assert event.content_type == "text/html"


def test_fetch_attachment_sends_the_request_and_yields_events() -> None:
    stub = _FakeBrowserStub()
    client = _client()
    with patch.object(browser_pb2_grpc, "BrowserServiceStub", _stub_factory(stub)):
        events = list(
            client.fetch_attachment(
                Platform.CINEASTE,
                "https://cineaste.co.kr/bbs/download.php?no=0",
                referer_url="https://cineaste.co.kr/bbs/board.php?wr_id=1",
            )
        )

    (request,) = stub.attachment_requests
    assert request.platform == common_pb2.Platform.PLATFORM_CINEASTE
    assert request.referer_url.endswith("wr_id=1")
    assert stub.metadata == [(("authorization", "Bearer k"),)]
    assert [e.status for e in events] == [
        FetchStatus.LOADING,
        FetchStatus.CHALLENGE_REQUIRED,
        FetchStatus.COMPLETED,
    ]
    assert events[1].viewer_url == CHALLENGE_VIEWER


def test_fetch_page_sends_platform_and_url() -> None:
    stub = _FakeBrowserStub()
    client = _client()
    with patch.object(browser_pb2_grpc, "BrowserServiceStub", _stub_factory(stub)):
        (page,) = list(client.fetch_page(Platform.NAVER, "https://blog.naver.com/x/1"))

    (request,) = stub.page_requests
    assert request.platform == common_pb2.Platform.PLATFORM_NAVER
    assert request.url == "https://blog.naver.com/x/1"
    assert page.html == "<html></html>"


class _FakeCliClient:
    def __init__(self, completed: FetchEvent) -> None:
        self.completed: FetchEvent = completed

    def fetch_attachment(
        self, _platform: Platform, _url: str, referer_url: str | None = None
    ) -> Iterator[FetchEvent]:
        assert referer_url is None
        return iter([self.completed])


def test_cli_saves_the_attachment_under_its_base_name(tmp_path: Path) -> None:
    completed = attachment_event_from_proto(_attachment_events()[2])
    completed.file_name = "../escape.zip"
    args = argparse.Namespace(
        platform="cineaste",
        url="https://cineaste.co.kr/bbs/download.php",
        referer=None,
        out_dir=str(tmp_path),
    )

    result = cli._cmd_fetch_attachment(  # pyright: ignore[reportPrivateUsage]
        _FakeCliClient(completed),  # pyright: ignore[reportArgumentType]
        args,
    )

    assert result == 0
    assert (tmp_path / "escape.zip").read_bytes() == b"PK\x03\x04"
