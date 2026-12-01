"""Restore a stored imauth session through a local Browser Harness connection."""

from __future__ import annotations

from typing import TYPE_CHECKING

from imauth.exceptions import ImauthAuthError, ImauthNotFoundError
from imauth.models import AuthStatus

if TYPE_CHECKING:
    from collections.abc import Callable

    from imauth.client import ImauthClient
    from imauth.models import Cookie, Platform


def restore_session(
    client: ImauthClient,
    platform: Platform,
    cdp: Callable[..., object],
) -> None:
    """Install the platform's stored session in the Browser Use browser."""
    _install_cookies(client.get_cookies(platform), cdp)


def _install_cookies(session: list[Cookie], cdp: Callable[..., object]) -> None:
    cookies: list[dict[str, str | int | bool]] = []
    for cookie in session:
        entry: dict[str, str | int | bool] = {
            "name": cookie.name,
            "value": cookie.value,
            "domain": cookie.domain,
            "path": cookie.path or "/",
            "httpOnly": cookie.http_only,
            "secure": cookie.secure,
        }
        if cookie.expires > 0:
            entry["expires"] = cookie.expires
        cookies.append(entry)
    if not cookies:
        message = "imauth has no stored cookies for this platform"
        raise ImauthNotFoundError(message)
    _ = cdp("Storage.setCookies", cookies=cookies)


def login_and_restore(
    client: ImauthClient,
    platform: Platform,
    cdp: Callable[..., object],
    open_viewer: Callable[[str], None],
    *,
    force_login: bool = False,
) -> None:
    """Reuse a valid imauth session or run login and install the new session."""
    if not force_login and client.validate_session(platform):
        try:
            restore_session(client, platform, cdp)
        except ImauthNotFoundError:
            pass  # The session can be removed between validation and retrieval.
        else:
            return

    for event in client.login(platform):
        if event.status == AuthStatus.WAITING_FOR_USER and event.viewer_url:
            open_viewer(event.viewer_url)
        if event.status == AuthStatus.CONNECTED:
            _install_cookies(event.cookies, cdp)
            return
        if event.status == AuthStatus.FAILED:
            break
    message = "imauth login ended before connecting"
    raise ImauthAuthError(message)
