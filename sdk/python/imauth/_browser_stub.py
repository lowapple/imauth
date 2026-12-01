"""Typed shapes of the generated BrowserService stubs.

``browser_pb2_grpc`` assigns its methods in ``__init__`` without types; these
protocols let the clients call them with checked request and response types.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Protocol

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Iterator, Sequence

    from imauth.v1 import browser_pb2


class BrowserStub(Protocol):
    def FetchPage(  # noqa: N802 - gRPC method name
        self,
        request: browser_pb2.FetchPageRequest,
        metadata: Sequence[tuple[str, str]],
    ) -> Iterator[browser_pb2.FetchPageResponse]: ...

    def FetchAttachment(  # noqa: N802 - gRPC method name
        self,
        request: browser_pb2.FetchAttachmentRequest,
        metadata: Sequence[tuple[str, str]],
    ) -> Iterator[browser_pb2.FetchAttachmentResponse]: ...


class AsyncBrowserStub(Protocol):
    def FetchPage(  # noqa: N802 - gRPC method name
        self,
        request: browser_pb2.FetchPageRequest,
        metadata: Sequence[tuple[str, str]],
    ) -> AsyncIterator[browser_pb2.FetchPageResponse]: ...

    def FetchAttachment(  # noqa: N802 - gRPC method name
        self,
        request: browser_pb2.FetchAttachmentRequest,
        metadata: Sequence[tuple[str, str]],
    ) -> AsyncIterator[browser_pb2.FetchAttachmentResponse]: ...
