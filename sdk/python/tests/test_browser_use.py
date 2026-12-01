from unittest.mock import Mock

from imauth.browser_use import login_and_restore
from imauth.client import ImauthClient
from imauth.models import AuthEvent, AuthStatus, Cookie, Platform


def test_login_and_restore_notifies_viewer_and_installs_session_cookies():
    client = Mock(spec=ImauthClient)
    client.validate_session.return_value = False
    cookie = Cookie(
        name="TOKEN",
        value="fixture",
        domain=".munpia.com",
        http_only=True,
        secure=True,
    )

    client.login.return_value = iter(
        [
            AuthEvent(status=AuthStatus.LOADING),
            AuthEvent(
                status=AuthStatus.WAITING_FOR_USER,
                viewer_url="http://localhost/viewer",
            ),
            AuthEvent(status=AuthStatus.CONNECTED, cookies=[cookie]),
        ]
    )
    viewer = Mock()
    cdp = Mock()

    login_and_restore(client, Platform.MUNPIA, cdp, viewer)

    viewer.assert_called_once_with("http://localhost/viewer")
    client.get_cookies.assert_not_called()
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
    client = Mock(spec=ImauthClient)
    client.validate_session.return_value = True
    client.get_cookies.return_value = [
        Cookie(name="TOKEN", value="fixture", domain=".munpia.com")
    ]
    viewer = Mock()
    cdp = Mock()

    login_and_restore(client, Platform.MUNPIA, cdp, viewer)

    client.validate_session.assert_called_once_with(Platform.MUNPIA)
    client.get_cookies.assert_called_once_with(Platform.MUNPIA)
    client.login.assert_not_called()
    viewer.assert_not_called()
    cdp.assert_called_once()
