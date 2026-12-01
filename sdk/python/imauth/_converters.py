"""Shared proto <-> model converters used by both sync and async clients."""

from imauth.exceptions import ImauthError
from imauth.models import (
    AuthEvent,
    AuthStatus,
    Cookie,
    FetchEvent,
    FetchStatus,
    Platform,
)
from imauth.v1 import browser_pb2, common_pb2

# Attachments are capped at 20 MiB on the server; gRPC's default receive limit
# is 4 MiB.
CHANNEL_OPTIONS = (("grpc.max_receive_message_length", 32 * 1024 * 1024),)

_PLATFORM_TO_PROTO = {
    Platform.INSTAGRAM: common_pb2.Platform.PLATFORM_INSTAGRAM,
    Platform.THREADS: common_pb2.Platform.PLATFORM_THREADS,
    Platform.NAVER: common_pb2.Platform.PLATFORM_NAVER,
    Platform.NOVELPIA: common_pb2.Platform.PLATFORM_NOVELPIA,
    Platform.MUNPIA: common_pb2.Platform.PLATFORM_MUNPIA,
    Platform.CINEASTE: common_pb2.Platform.PLATFORM_CINEASTE,
}
_PROTO_TO_PLATFORM = {
    1: "instagram",
    2: "threads",
    3: "naver",
    4: "novelpia",
    5: "munpia",
    6: "cineaste",
}

_FETCH_STATUS_MAP: dict[int, FetchStatus] = {
    browser_pb2.FetchStatus.FETCH_STATUS_LOADING: FetchStatus.LOADING,
    browser_pb2.FetchStatus.FETCH_STATUS_CHALLENGE_REQUIRED: (
        FetchStatus.CHALLENGE_REQUIRED
    ),
    browser_pb2.FetchStatus.FETCH_STATUS_COMPLETED: FetchStatus.COMPLETED,
}

_STATUS_MAP: dict[int, AuthStatus] = {
    common_pb2.AuthStatus.AUTH_STATUS_IDLE: AuthStatus.IDLE,
    common_pb2.AuthStatus.AUTH_STATUS_LOADING: AuthStatus.LOADING,
    common_pb2.AuthStatus.AUTH_STATUS_AUTHENTICATING: AuthStatus.AUTHENTICATING,
    common_pb2.AuthStatus.AUTH_STATUS_WAITING_FOR_USER: AuthStatus.WAITING_FOR_USER,
    common_pb2.AuthStatus.AUTH_STATUS_CONNECTED: AuthStatus.CONNECTED,
    common_pb2.AuthStatus.AUTH_STATUS_FAILED: AuthStatus.FAILED,
}


def platform_to_proto(platform: Platform) -> common_pb2.Platform:
    return _PLATFORM_TO_PROTO.get(
        platform,
        common_pb2.Platform.PLATFORM_UNSPECIFIED,
    )


def platform_from_proto(value: int) -> str:
    return _PROTO_TO_PLATFORM.get(value, "unknown")


def cookie_from_proto(c) -> Cookie:
    return Cookie(
        name=c.name,
        value=c.value,
        domain=c.domain,
        path=c.path,
        expires=c.expires,
        http_only=c.http_only,
        secure=c.secure,
    )


def cookie_to_proto(c: Cookie):
    return common_pb2.Cookie(
        name=c.name,
        value=c.value,
        domain=c.domain,
        path=c.path,
        expires=c.expires,
        http_only=c.http_only,
        secure=c.secure,
    )


def auth_event_from_proto(event) -> AuthEvent:
    return AuthEvent(
        status=_STATUS_MAP.get(event.status, AuthStatus.IDLE),
        session_id=getattr(event, "session_id", ""),
        message=event.message,
        requires_input=event.requires_input,
        input_type=event.input_type,
        cookies=[cookie_from_proto(c) for c in event.cookies],
        viewer_url=getattr(event, "viewer_url", ""),
    )


class UnknownFetchStatusError(ImauthError):
    """The server sent a fetch status this SDK does not know."""

    def __init__(self, value: int) -> None:
        super().__init__(f"unknown fetch status {value}")


def _fetch_status(value: int) -> FetchStatus:
    # An unknown status (UNSPECIFIED or one a newer server added) must not
    # read as "still loading", or callers would wait forever.
    status = _FETCH_STATUS_MAP.get(value)
    if status is None:
        raise UnknownFetchStatusError(value)
    return status


def page_event_from_proto(event: browser_pb2.FetchPageResponse) -> FetchEvent:
    return FetchEvent(
        status=_fetch_status(event.status),
        message=event.message,
        viewer_url=event.viewer_url,
        final_url=event.final_url,
        http_status=event.http_status,
        content_type="text/html" if event.html else "",
        title=event.title,
        html=event.html,
    )


def attachment_event_from_proto(
    event: browser_pb2.FetchAttachmentResponse,
) -> FetchEvent:
    return FetchEvent(
        status=_fetch_status(event.status),
        message=event.message,
        viewer_url=event.viewer_url,
        final_url=event.final_url,
        http_status=event.http_status,
        content_type=event.content_type,
        file_name=event.file_name,
        content=bytes(event.content),
    )


def status_response_to_event(resp, session_id: str) -> AuthEvent:
    """Convert a StatusResponse into an AuthEvent. The proto field is the same
    int enum used by AuthEvent (not a string), so reuse `_STATUS_MAP`."""
    return AuthEvent(
        status=_STATUS_MAP.get(getattr(resp, "status", 0), AuthStatus.IDLE),
        session_id=session_id,
        message=getattr(resp, "message", ""),
        requires_input=getattr(resp, "requires_input", False),
        input_type=getattr(resp, "input_type", ""),
    )


def api_key_metadata(api_key):
    """Build gRPC call metadata for an optional API key. Returns () when None."""
    if not api_key:
        return ()
    return (("authorization", f"Bearer {api_key}"),)
