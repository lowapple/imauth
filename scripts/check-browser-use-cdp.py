"""Verify Browser Use can reuse and transfer a local Chromium session."""

import asyncio
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from browser_use import Browser


HARNESS_CHECK = """
import json
import sys
import time
from browser_harness.helpers import cdp

origin, mode = sys.argv[1:]
for _ in range(50):
    targets = cdp("Target.getTargets")["targetInfos"]
    pages = [
        target for target in targets
        if target["type"] == "page" and target["url"] == origin + "/"
    ]
    if len(pages) == 1:
        break
    time.sleep(0.1)
else:
    raise RuntimeError("Chromium did not finish loading the fixture tab")
session = cdp("Target.attachToTarget", targetId=pages[0]["targetId"], flatten=True)["sessionId"]


def response():
    result = cdp(
        "Runtime.evaluate",
        session_id=session,
        expression="fetch('/', {cache: 'no-store'}).then(response => response.text())",
        awaitPromise=True,
        returnByValue=True,
    )
    return result["result"].get("value")


if mode == "source":
    assert response() == "authenticated"
    cookies = cdp("Network.getCookies", session_id=session, urls=[origin])["cookies"]
    assert len(cookies) == 1 and cookies[0]["httpOnly"]
    fields = ("name", "value", "domain", "path", "httpOnly", "secure")
    print(json.dumps({field: cookies[0][field] for field in fields}))
else:
    assert response() == "anonymous"
    cookie = json.load(sys.stdin)
    cdp("Storage.setCookies", cookies=[cookie])
    assert response() == "authenticated"
    assert not cdp(
        "Runtime.evaluate", session_id=session, expression="document.cookie", returnByValue=True
    )["result"]["value"], "HttpOnly cookie is visible to page JavaScript"
"""


MUNPIA_LOGIN_URL = "https://nssl.munpia.com/login"
MUNPIA_HOME_URL = "https://www.munpia.com/"

MUNPIA_CHECK = """
import json
import sys
import time
from urllib.parse import urlsplit
from browser_harness.helpers import cdp, drain_events

login_url, home_url, mode = sys.argv[1:]
for _ in range(80):
    targets = cdp("Target.getTargets")["targetInfos"]
    pages = [page for page in targets if page["type"] == "page" and page["url"] == login_url]
    if len(pages) == 1:
        break
    time.sleep(0.1)
else:
    sys.exit("Munpia login page did not load")

target = pages[0]["targetId"]
session = cdp("Target.attachToTarget", targetId=target, flatten=True)["sessionId"]
cdp("Page.enable", session_id=session)
cdp("Network.enable", session_id=session)
drain_events()
login = json.load(sys.stdin)
expression = r'''((login, expectedUrl) => {
    const form = document.querySelector("#loginForm");
    const user = form?.querySelector("input#username[name=username]");
    const password = form?.querySelector("input#password[name=password][type=password]");
    const submit = form?.querySelector("button#submitButton[type=submit]");
    if (location.href !== expectedUrl || window.top !== window ||
        !user || !password || !submit ||
        form.action !== expectedUrl || form.method !== "post" ||
        submit.hasAttribute("formaction") || submit.hasAttribute("formmethod")) {
        return "unexpected-form";
    }
    if (!login) return "ready";
    user.value = login.username;
    user.dispatchEvent(new Event("input", {bubbles: true}));
    password.value = login.password;
    password.dispatchEvent(new Event("input", {bubbles: true}));
    if (submit.disabled) return "disabled";
    if (document.querySelector(".g-recaptcha, iframe[src*='/recaptcha/']")) {
        return "manual-challenge";
    }
    setTimeout(() => submit.click(), 0);
    return "submitted";
})'''
result = cdp(
    "Runtime.evaluate", session_id=session, returnByValue=True,
    expression=expression + "(" + json.dumps(login) + "," + json.dumps(login_url) + ")",
)
outcome = result.get("result", {}).get("value")
if mode == "munpia-preflight":
    if outcome != "ready":
        sys.exit("Munpia login form did not match expectations")
    sys.exit(0)
if outcome not in {"submitted", "manual-challenge"}:
    sys.exit("Munpia login form could not be submitted")
if outcome == "manual-challenge":
    print("Munpia requires CAPTCHA. Complete it and click Login in Chrome.", file=sys.stderr)

post_id = None
post_status = None
dialog = False
deferred_password_change = False
defer_password_change = r'''(() => {
    if (location.origin !== "https://nssl.munpia.com" ||
        location.pathname !== "/memberPasswordChange" || window.top !== window) return false;
    const choices = [...document.querySelectorAll("button, a, input[type=button], input[type=submit]")]
        .filter(element =>
            (element.value || element.textContent).trim() === "다음에 변경하기" &&
            !element.disabled && element.getClientRects().length > 0);
    if (choices.length !== 1) return false;
    setTimeout(() => choices[0].click(), 0);
    return true;
})()'''
deadline = time.monotonic() + (100 if outcome == "manual-challenge" else 20)
while time.monotonic() < deadline:
    for event in drain_events():
        if event.get("session_id") != session:
            continue
        method = event.get("method")
        params = event.get("params", {})
        if method == "Page.javascriptDialogOpening":
            dialog = True
            print("Munpia opened a browser dialog. Check the Chrome window.", file=sys.stderr)
            deadline = max(deadline, time.monotonic() + 90)
        if method == "Network.requestWillBeSent":
            request = params.get("request", {})
            if request.get("url") == login_url and request.get("method") == "POST":
                post_id = params["requestId"]
            elif post_id and params.get("requestId") == post_id and params.get("redirectResponse"):
                post_status = params["redirectResponse"]["status"]
        if method == "Network.responseReceived" and post_id and params.get("requestId") == post_id:
            if params.get("response", {}).get("url") == login_url:
                post_status = params["response"]["status"]

    page = cdp("Target.getTargetInfo", targetId=target)["targetInfo"]
    destination = urlsplit(page["url"])
    if (destination.scheme, destination.netloc, destination.path) == (
        "https", "nssl.munpia.com", "/memberPasswordChange"
    ):
        if not deferred_password_change:
            result = cdp(
                "Runtime.evaluate", session_id=session, returnByValue=True,
                expression=defer_password_change,
            )
            if result.get("result", {}).get("value") is True:
                deferred_password_change = True
                deadline = max(deadline, time.monotonic() + 15)
                print("Munpia password-change prompt deferred.", file=sys.stderr)
    if page["url"].startswith(home_url):
        break
    time.sleep(0.25)
else:
    if deferred_password_change:
        sys.exit("Munpia stayed on the password-change flow after selecting Change later.")
    if (destination.scheme, destination.netloc, destination.path) == (
        "https", "nssl.munpia.com", "/memberPasswordChange"
    ):
        sys.exit("Munpia password-change page did not offer a usable Change later control.")
    online = "yes" if post_id else "not observed"
    sys.exit(f"Munpia did not reach its homepage (login POST: {online}, HTTP: {post_status}, dialog: {dialog})")
cookies = cdp("Network.getCookies", session_id=session, urls=[home_url, login_url])["cookies"]
if not any(cookie["name"] == "TOKEN" and cookie["value"] for cookie in cookies):
    sys.exit("Munpia did not issue its session cookie")

probe = cdp("Target.createTarget", url=login_url)["targetId"]
for _ in range(80):
    page = cdp("Target.getTargetInfo", targetId=probe)["targetInfo"]
    if page["url"].startswith(home_url):
        sys.exit(0)
    time.sleep(0.15)
sys.exit("Munpia did not redirect the authenticated login-page probe")
"""


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/seed":
            self.send_response(302)
            self.send_header("Set-Cookie", "fixture=authenticated; HttpOnly; Path=/")
            self.send_header("Location", "/")
            self.end_headers()
            return
        self.send_response(200)
        self.end_headers()
        authenticated = self.headers.get("Cookie") == "fixture=authenticated"
        self.wfile.write(b"authenticated" if authenticated else b"anonymous")

    def log_message(self, *_args):
        pass


async def check(chrome, origin, profile, mode, cookie):
    port_file = profile / "DevToolsActivePort"
    for _ in range(100):
        if port_file.exists() and len(lines := port_file.read_text().splitlines()) == 2:
            break
        if chrome.poll() is not None:
            raise RuntimeError("Chromium exited before opening CDP")
        await asyncio.sleep(0.1)
    else:
        raise RuntimeError("Chromium did not open CDP")

    browser = Browser(cdp_url=f"ws://127.0.0.1:{lines[0]}{lines[1]}", keep_alive=True)
    worker_env = await browser.start()
    try:
        live = mode.startswith("munpia-")
        worker = MUNPIA_CHECK if live else HARNESS_CHECK
        args = [MUNPIA_LOGIN_URL, MUNPIA_HOME_URL, mode] if live else [origin, mode]
        env = {**os.environ, **worker_env}
        env.pop("BW_SESSION", None)
        result = subprocess.run(
            [sys.executable, "-c", worker, *args],
            env=env,
            input=json.dumps(cookie),
            stdout=subprocess.PIPE,
            text=True,
            check=False,
            timeout=135 if mode == "munpia-live" else 15,
        )
        if result.returncode:
            raise SystemExit(result.returncode)
        if mode == "source":
            return json.loads(result.stdout)
    finally:
        await browser.stop()


def check_profile(origin, mode, cookie=None):
    with tempfile.TemporaryDirectory() as directory:
        profile = Path(directory)
        url = f"{origin}/seed" if mode == "source" else f"{origin}/"
        if mode.startswith("munpia-"):
            url = MUNPIA_LOGIN_URL
        chrome_env = os.environ.copy()
        chrome_env.pop("BW_SESSION", None)
        with subprocess.Popen(
            [
                os.environ["CHROME_BIN"],
                *([] if mode == "munpia-live" else ["--headless=new"]),
                "--no-first-run",
                "--remote-debugging-port=0",
                f"--user-data-dir={profile}",
                url,
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            env=chrome_env,
        ) as chrome:
            try:
                return asyncio.run(check(chrome, origin, profile, mode, cookie))
            finally:
                if chrome.poll() is None:
                    chrome.terminate()
                    try:
                        chrome.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        chrome.kill()


def munpia_credentials():
    if not os.environ.get("BW_SESSION"):
        raise SystemExit("BW_SESSION is missing. Run from the terminal with the unlocked vault.")
    installed_bw = shutil.which("bw")
    command = [installed_bw] if installed_bw else [
        "npm", "exec", "--offline", "--package=@bitwarden/cli", "--", "bw"
    ]
    result = subprocess.run(
        [*command, "list", "items", "--url", MUNPIA_HOME_URL, "--nointeraction"],
        capture_output=True,
        text=True,
        timeout=30,
    )
    if result.returncode:
        raise SystemExit("Bitwarden item lookup failed. Check that bw status is unlocked.")
    matches = []
    for item in json.loads(result.stdout):
        login = item.get("login") or {}
        if login.get("username") and login.get("password"):
            matches.append({"username": login["username"], "password": login["password"]})
    if len(matches) != 1:
        raise SystemExit(f"Expected one Munpia login item, found {len(matches)}.")
    return matches[0]


def main():
    if sys.argv[1:] == ["--munpia-preflight"]:
        check_profile("", "munpia-preflight")
        print("PASS: Browser Use found the expected live Munpia form")
        return
    if sys.argv[1:] == ["--munpia-live"]:
        login = munpia_credentials()
        os.environ.pop("BW_SESSION")
        check_profile("", "munpia-live", login)
        print("PASS: Munpia accepted the login and Browser Use verified the authenticated tab")
        return
    if sys.argv[1:]:
        raise SystemExit("Usage: check-browser-use-cdp.py [--munpia-preflight | --munpia-live]")
    with TemporaryFixture() as server:
        origin = f"http://127.0.0.1:{server.server_port}"
        cookie = check_profile(origin, "source")
        print("PASS: Browser Use reused the authenticated tab")
        check_profile(origin, "destination", cookie)
        print("PASS: A separate Browser Use profile was anonymous before transfer and authenticated after")


class TemporaryFixture(ThreadingHTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1", 0), Fixture)

    def __enter__(self):
        self.thread = threading.Thread(target=self.serve_forever, daemon=True)
        self.thread.start()
        return self

    def __exit__(self, *_args):
        self.shutdown()
        self.thread.join()
        self.server_close()


if __name__ == "__main__":
    main()
