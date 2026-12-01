"""Async imauth client."""

from collections.abc import AsyncIterator
from contextlib import suppress
from typing import TYPE_CHECKING, cast

import grpc
import grpc.aio

from imauth._converters import (
    CHANNEL_OPTIONS,
    api_key_metadata,
    attachment_event_from_proto,
    auth_event_from_proto,
    cookie_from_proto,
    cookie_to_proto,
    page_event_from_proto,
    platform_from_proto,
    platform_to_proto,
    status_response_to_event,
)
from imauth.exceptions import ImauthNotFoundError, translate_rpc_errors
from imauth.models import (
    AuthEvent,
    Cookie,
    CredentialInfo,
    FetchEvent,
    Platform,
    SessionValidation,
)
from imauth.v1 import (
    auth_pb2,
    auth_pb2_grpc,
    browser_pb2,
    browser_pb2_grpc,
    common_pb2,
    credential_pb2,
    credential_pb2_grpc,
    session_pb2,
    session_pb2_grpc,
)

if TYPE_CHECKING:
    from imauth._browser_stub import AsyncBrowserStub

# Backward-compat private aliases.
_platform_to_proto = platform_to_proto
_platform_from_proto = platform_from_proto
_cookie_from_proto = cookie_from_proto
_cookie_to_proto = cookie_to_proto
_auth_event_from_proto = auth_event_from_proto


class AsyncImauthClient:
    """Async client for imauth gRPC server.

    Pass `api_key` when the server is started with `IMAUTH_API_KEY`/`--api-key`;
    the SDK will attach `authorization: Bearer <key>` to every call.
    """

    def __init__(
        self,
        server_address: str = "localhost:6100",
        api_key: str | None = None,
        root_certificates: bytes | None = None,
        server_name: str | None = None,
    ):
        self.server_address = server_address
        self.api_key = api_key
        if root_certificates is None and server_name is None:
            self._channel = grpc.aio.insecure_channel(
                server_address, options=CHANNEL_OPTIONS
            )
        else:
            credentials = grpc.ssl_channel_credentials(
                root_certificates=root_certificates
            )
            options = CHANNEL_OPTIONS + (
                (("grpc.ssl_target_name_override", server_name),)
                if server_name is not None
                else ()
            )
            self._channel = grpc.aio.secure_channel(
                server_address,
                credentials,
                options=options,
            )

    def _meta(self):
        return api_key_metadata(self.api_key)

    # --- auth -------------------------------------------------------------

    async def login(
        self,
        platform: Platform,
    ) -> AsyncIterator[AuthEvent]:
        """Start login (user-driven via browser) and yield auth events."""
        stub = auth_pb2_grpc.AuthServiceStub(self._channel)
        req = auth_pb2.LoginRequest(
            platform=platform_to_proto(platform),
        )
        with translate_rpc_errors():
            async for event in stub.Login(req, metadata=self._meta()):
                yield auth_event_from_proto(event)

    async def get_status(self, session_id: str) -> AuthEvent | None:
        """Get current status of a session. Returns None if the session is unknown."""
        stub = auth_pb2_grpc.AuthServiceStub(self._channel)
        req = auth_pb2.StatusRequest(session_id=session_id)
        with suppress(ImauthNotFoundError), translate_rpc_errors():
            resp = await stub.GetStatus(req, metadata=self._meta())
            return status_response_to_event(resp, session_id)
        return None

    async def cancel(self, session_id: str) -> None:
        """Cancel an in-flight session. Idempotent — NOT_FOUND is suppressed."""
        stub = auth_pb2_grpc.AuthServiceStub(self._channel)
        req = auth_pb2.CancelRequest(session_id=session_id)
        with suppress(ImauthNotFoundError), translate_rpc_errors():
            await stub.Cancel(req, metadata=self._meta())

    # --- session ----------------------------------------------------------

    async def get_cookies(
        self,
        platform: Platform,
        domains: list[str] | None = None,
    ) -> list[Cookie]:
        """Get stored cookies for a platform, optionally filtered by domain."""
        stub = session_pb2_grpc.SessionServiceStub(self._channel)
        req = session_pb2.GetCookiesRequest(
            platform=platform_to_proto(platform),
            domains=domains or [],
        )
        with translate_rpc_errors():
            resp = await stub.GetCookies(req, metadata=self._meta())
        return [cookie_from_proto(c) for c in resp.cookies]

    async def update_cookies(self, platform: Platform, cookies: list[Cookie]) -> None:
        """Save cookies, preserving existing cookies omitted from the update."""
        stub = session_pb2_grpc.SessionServiceStub(self._channel)
        req = session_pb2.UpdateCookiesRequest(
            platform=platform_to_proto(platform),
            cookies=[cookie_to_proto(c) for c in cookies],
        )
        with translate_rpc_errors():
            await stub.UpdateCookies(req, metadata=self._meta())

    async def export_netscape(self, platform: Platform) -> str:
        """Export cookies in Netscape format."""
        stub = session_pb2_grpc.SessionServiceStub(self._channel)
        req = session_pb2.ExportRequest(platform=platform_to_proto(platform))
        with translate_rpc_errors():
            resp = await stub.ExportNetscape(req, metadata=self._meta())
        return resp.content

    async def validate_session(self, platform: Platform) -> bool:
        """Return True if the platform session is signed in.

        The server asks the provider. When the provider cannot be reached or
        answers in an unrecognized shape, the stored session cookie decides and
        this can still return True; check ``validate_session_details().verified``
        to know whether the provider confirmed it.
        """
        return (await self.validate_session_details(platform)).valid

    async def validate_session_details(self, platform: Platform) -> SessionValidation:
        stub = session_pb2_grpc.SessionServiceStub(self._channel)
        req = session_pb2.ValidateRequest(platform=platform_to_proto(platform))
        with translate_rpc_errors():
            resp = cast(
                "session_pb2.ValidationResult",
                await stub.ValidateSession(req, metadata=self._meta()),
            )
        return SessionValidation(
            valid=bool(resp.valid),
            expires_at=resp.expires_at,
            session_cookie_name=resp.session_cookie_name,
            verified=resp.verified,
        )

    async def get_connection_status(self) -> dict[str, bool]:
        """Get connection status for all platforms."""
        stub = session_pb2_grpc.SessionServiceStub(self._channel)
        with translate_rpc_errors():
            resp = await stub.GetConnectionStatus(
                common_pb2.Empty(), metadata=self._meta()
            )
        return dict(resp.platforms)

    # --- browser fetch ----------------------------------------------------

    async def fetch_page(
        self, platform: Platform, url: str
    ) -> AsyncIterator[FetchEvent]:
        """Open ``url`` in the signed-in imauth browser and yield fetch events.

        The last event is ``COMPLETED`` with the page HTML. A
        ``CHALLENGE_REQUIRED`` event means a bot check waits at its
        ``viewer_url``; the fetch continues once it is passed. Only the
        platform's own hosts are allowed.
        """
        stub = cast(
            "AsyncBrowserStub", browser_pb2_grpc.BrowserServiceStub(self._channel)
        )
        req = browser_pb2.FetchPageRequest(
            platform=platform_to_proto(platform), url=url
        )
        with translate_rpc_errors():
            async for event in stub.FetchPage(req, metadata=self._meta()):
                yield page_event_from_proto(event)

    async def fetch_attachment(
        self, platform: Platform, url: str, referer_url: str | None = None
    ) -> AsyncIterator[FetchEvent]:
        """Download an attachment in the signed-in imauth browser.

        ``referer_url`` (the page linking to it) is opened first. The last
        event is ``COMPLETED`` with ``file_name`` and ``content``.
        """
        stub = cast(
            "AsyncBrowserStub", browser_pb2_grpc.BrowserServiceStub(self._channel)
        )
        req = browser_pb2.FetchAttachmentRequest(
            platform=platform_to_proto(platform),
            url=url,
            referer_url=referer_url or "",
        )
        with translate_rpc_errors():
            async for event in stub.FetchAttachment(req, metadata=self._meta()):
                yield attachment_event_from_proto(event)

    # --- credentials ------------------------------------------------------

    async def save_credentials(
        self,
        platform: Platform,
        username: str,
        password: str,
        twofa_method: str | None = None,
    ) -> None:
        """Save credentials for a platform."""
        stub = credential_pb2_grpc.CredentialServiceStub(self._channel)
        req = credential_pb2.SaveCredentialRequest(
            platform=platform_to_proto(platform),
            username=username,
            password=password,
            twofa_method=twofa_method or "",
        )
        with translate_rpc_errors():
            await stub.Save(req, metadata=self._meta())

    async def get_credentials(self, platform: Platform) -> CredentialInfo | None:
        """Get stored credential info for a platform. Returns None on NOT_FOUND."""
        stub = credential_pb2_grpc.CredentialServiceStub(self._channel)
        req = credential_pb2.GetCredentialRequest(platform=platform_to_proto(platform))
        with suppress(ImauthNotFoundError), translate_rpc_errors():
            resp = await stub.Get(req, metadata=self._meta())
            return CredentialInfo(
                platform=Platform(platform_from_proto(resp.platform)),
                username=resp.username,
                has_password=resp.has_password,
                twofa_method=resp.twofa_method,
            )
        return None

    async def delete_credentials(self, platform: Platform) -> bool:
        """Delete stored credentials for a platform. Returns True if existed."""
        stub = credential_pb2_grpc.CredentialServiceStub(self._channel)
        req = credential_pb2.DeleteCredentialRequest(
            platform=platform_to_proto(platform)
        )
        with suppress(ImauthNotFoundError), translate_rpc_errors():
            await stub.Delete(req, metadata=self._meta())
            return True
        return False

    async def close(self) -> None:
        await self._channel.close()
