from unittest.mock import Mock

from imauth.browser_use import login_and_restore
from imauth.client import ImauthClient
from imauth.models import AuthEvent, AuthStatus, Cookie, Platform


def test_login_and_restore_notifies_viewer_and_installs_session_cookies():
    cookie = Cookie(
        name="TOKEN",
        value="fixture",
        domain=".munpia.com",
        http_only=True,
        secure=True,
    )

    events = iter(
        [
            AuthEvent(status=AuthStatus.LOADING),
            AuthEvent(
                status=AuthStatus.WAITING_FOR_USER,
                viewer_url="http://localhost/viewer",
            ),
            AuthEvent(status=AuthStatus.CONNECTED, cookies=[cookie]),
        ]
    )
    get_cookies = Mock()
    client = Mock(
        spec=ImauthClient,
        validate_session=Mock(return_value=False),
        login=Mock(return_value=events),
        get_cookies=get_cookies,
    )
    viewer = Mock()
    cdp = Mock()

    login_and_restore(client, Platform.MUNPIA, cdp, viewer)

    viewer.assert_called_once_with("http://localhost/viewer")
    get_cookies.assert_not_called()
    cdp.assert_called_once_with(
        "Storage.setCookies",
        cookies=[
            {
                "name": "TOKEN",
                "value": "fixture",
                "domain": ".munpia.com",
                "path": "/",
                "httpOnly": True,
                "secure": True,
            }
        ],
    )


def test_login_and_restore_reuses_valid_session_without_starting_login():
    validate_session = Mock(return_value=True)
    get_cookies = Mock(
        return_value=[Cookie(name="TOKEN", value="fixture", domain=".munpia.com")]
    )
    login = Mock()
    client = Mock(
        spec=ImauthClient,
        validate_session=validate_session,
        get_cookies=get_cookies,
        login=login,
    )
    viewer = Mock()
    cdp = Mock()

    login_and_restore(client, Platform.MUNPIA, cdp, viewer)

    validate_session.assert_called_once_with(Platform.MUNPIA)
    get_cookies.assert_called_once_with(Platform.MUNPIA)
    login.assert_not_called()
    viewer.assert_not_called()
    cdp.assert_called_once()
