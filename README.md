# imauth

Browser-based authentication service with gRPC API. Login uses a user-driven Chromium and a lightweight screencast viewer, usable from phones and desktops, for 2FA, CAPTCHA, and other interactive challenges.

## Quick Start (Docker Compose)

```bash
# 1. Copy the example env file and fill in secrets
cp .env.template .env
# Edit .env:
#   - IMAUTH_ENCRYPTION_KEY  (required, 32-byte base64)
#   - IMAUTH_VIEWER_TOKEN    (required, generate with `openssl rand -hex 32`)
#   - IMAUTH_API_KEY         (required, generate with `openssl rand -hex 32`)

# 2. Start all services
docker compose up -d

# 3. Verify
docker compose ps
```

### Default Exposed Ports

| Host Port | Container / Service | Purpose                      | Required             |
| --------- | ------------------- | ---------------------------- | -------------------- |
| **6100**  | `server:50051`      | gRPC API                     | ✅ Always            |
| **6101**  | `chrome-0-proxy:8080` | Browser viewer (loopback by default) | ✅ User-driven login |

> **Note:** All external ports live in the `610X` range to avoid collisions with other services.

The viewer proxy requires `IMAUTH_VIEWER_TOKEN`. A valid token in the generated
viewer URL is exchanged for an `HttpOnly`, `SameSite=Strict` session cookie and
immediately redirected to the same path without the token. The cookie authorizes
subsequent assets and WebSocket connections. Proxy access logs are disabled,
and viewer responses disable caching and referrers and apply restrictive CSP,
frame, content-type, and permissions headers.

The gRPC API and viewer are both published only on `127.0.0.1`, and
Compose refuses to start when the API key, viewer token, or encryption key is
missing. Compose does not provide a non-loopback bind override because its
published services do not terminate TLS. For remote viewer access, publish the
loopback endpoint through Tailscale or an HTTPS reverse proxy, then set
`IMAUTH_VIEWER_SCHEME=https` and `IMAUTH_VIEWER_COOKIE_SECURE=Secure`. Treat the
initial viewer URL as a secret until its first redirect.

### Internal-only Ports (not exposed to host)

| Port | Service        | Purpose                        |
| ---- | -------------- | ------------------------------ |
| 9223 | `chrome-0`     | On-demand CDP relay for the server |
| 9222 | `chrome-0` loopback | Chromium CDP, available while the browser is running |
| 6901 | `chrome-0` | Screencast viewer (page + WebSocket), reached only through the proxy |

## Environment Variables

Application environment variables use the `IMAUTH_` prefix. The Chrome image also accepts `BROWSER_WINDOW_SIZE` (default `1366x768`), the browser window size used when no viewer is attached, and `VIEWER_ALLOWED_ORIGINS`, the public viewer origin (`scheme://host:port`, comma-separated). The viewer accepts WebSockets only from that origin; Compose derives it from `IMAUTH_VIEWER_SCHEME`, `IMAUTH_HOSTNAME`, and `IMAUTH_NOVNC_PORT_0`, so it must match the URL users open.

| Variable                       | Default     | Description                                      |
| ------------------------------ | ----------- | ------------------------------------------------ |
| `IMAUTH_ENCRYPTION_KEY`        | —           | **Required.** 32-byte base64-encoded AES-256 key |
| `IMAUTH_API_KEY`               | —           | **Required.** gRPC API key for client auth       |
| `IMAUTH_VIEWER_TOKEN`          | —           | **Required.** Static browser viewer access token |
| `IMAUTH_HOSTNAME`              | `localhost` | Hostname used in browser viewer URLs             |
| `IMAUTH_HOSTPORT`              | `6100`      | Host port mapped to gRPC (50051)                 |
| `IMAUTH_NOVNC_PORT_0`          | `6101`      | Host port for the browser viewer (legacy name)    |
| `IMAUTH_VIEWER_SCHEME`         | `http`      | Public viewer URL scheme (`https` behind TLS)     |
| `IMAUTH_VIEWER_COOKIE_SECURE`  | —           | Set to `Secure` behind an HTTPS viewer endpoint  |
| `IMAUTH_DATA`                  | `../imauth-data` | Host directory for persisted chrome/server data |
| `IMAUTH_BROWSER_IDLE_TIMEOUT_SECS` | `60` | Stop Chromium after the last CDP connection is released |
| `IMAUTH_BROWSER_ACQUIRE_TIMEOUT_SECS` | `30` | Maximum wait for an occupied browser slot |
| `IMAUTH_CDP_CONNECT_TIMEOUT_SECS` | `30` | Connection budget per Chrome instance, including cold startup |
| `IMAUTH_PAGE_TIMEOUT_SECS` | `30` | Login page navigation timeout |
| `IMAUTH_LOGIN_TIMEOUT_SECS` | `300` | User login budget starting at `WaitingForUser`; persistence has a separate five-second budget |
| `IMAUTH_MAX_PENDING_LOGINS` | `8` | Extra admitted logins beyond the number of configured CDP endpoints |
| `IMAUTH_SESSION_REFRESH_INTERVAL_SECS` | `21600` | How often stored sessions are checked with their provider (`0` disables) |

### Browser lifecycle and login limits

The Chrome sidecar starts only a small CDP supervisor and the viewer server.
The first CDP request starts Chromium on a private Xvfb display (no desktop or
VNC server); simultaneous requests share that startup. `GET :9223/healthz`
checks the supervisor without starting Chrome. After the last CDP connection
closes and the idle interval expires, Chromium stops and the mounted profile
remains available for the next login. A viewer tab alone neither starts the
browser nor keeps it alive; start a login through the API before opening its
viewer URL.

### Keeping sessions signed in

- **Keep-signed-in box.** After the login page loads, imauth turns on Naver's
  "로그인 상태 유지" and keeps Munpia's "자동 로그인" on, so their session cookies
  outlive the browser. Without it Naver's `NID_AUT`/`NID_SES` are
  browser-session cookies that Naver soon stops accepting. Novelpia's email
  login always issues its long-lived `AUTOLOGIN`, and Instagram's `sessionid`
  is long-lived without a choice.
- **Provider check.** `ValidateSession` and `GetConnectionStatus` ask the
  provider instead of only looking at stored cookies: one plain HTTP request
  with the stored cookies, no browser. Instagram/Threads request
  `/accounts/edit/` and Naver `nid.naver.com/user2/help/myInfo` (signed out
  means a redirect to the login page); Munpia requests its login page (signed in
  means a redirect to `www.munpia.com`; any other redirect is inconclusive); Novelpia reads `const mem_no` on its home page
  (0 means guest). A verdict on an unchanged session is reused for five
  minutes. When the provider cannot be reached or answers in another shape,
  the result falls back to the stored session cookie and `ValidationResult.verified`
  is `false`.
- **Refresh.** Every `IMAUTH_SESSION_REFRESH_INTERVAL_SECS` (6 hours by
  default, starting at server start) the server runs that check for every
  stored session. Cookies the provider sets in a conclusive answer are saved,
  so reissued tokens and later expiries replace the stored ones, and a provider
  that expires the session cookie marks it signed out.

### Browser viewer

The viewer URL opens a small page that streams the login tab with the CDP
screencast API and forwards input back to it:

- The page reports its size and whether it has a touch screen. Chromium then
  emulates that screen, so a phone gets the mobile login page with touch input
  and a desktop gets a desktop-sized page with mouse and wheel input. On phones
  the emulated height stays fixed while the keyboard is open.
- On phones, transparent real inputs are laid over the remote page's text
  fields (positions refreshed every 0.7 s). Tapping a field is therefore a
  native tap on an input, which is what makes iOS raise the keyboard. Taps
  elsewhere do not open the keyboard.
- Typing happens in place, with no separate input bar: one invisible real
  input lies over the remote field being edited (moved there on the tap and
  when the page reports its focused field), so the device keyboard, paste,
  one-time-code autofill, and the IME candidate window work on the spot. What
  the user sees is the remote page drawing the text and caret. An uncommitted
  IME composition is shown by the remote field itself with
  `Input.imeSetComposition` (Korean ㅎ → 하 → 한 appears as it is typed),
  committed text is sent with `Input.insertText`, and deletions as Backspace.
  Keyboards that edit without composition events (the iOS Korean keyboard can
  replace ㄱ with 가) arrive as plain diffs. The input switches to a password
  field when the focused page field is a password.
- While typing on a phone, a strip above the keyboard offers ⌫ (a remote
  Backspace even when nothing was typed here), ⇥ (next field), and ↵.
- Zoom defaults to auto: after each page load (and every two seconds for
  single-page apps) the viewer measures the page width, and a page wider than
  the screen is laid out at its own width and shrunk to fit (down to 50%), so
  nothing is cut off or slides sideways when a field takes focus. The −/+
  buttons pick a fixed zoom between 50% and 125% instead (remembered per
  browser); tapping the zoom label returns to auto.
- Frames are JPEG and acknowledged by the viewer, so a slow connection lowers
  the frame rate instead of building a backlog.
- New tabs and popups are shown automatically; a tab menu appears when more
  than one login page is open. The shown tab is brought to the front, because
  Chromium does not paint background tabs.
- Closing the viewer removes the emulation; the user agent is never changed.
- Only one viewer drives the browser. Opening the viewer elsewhere takes over
  and the older one offers "continue here"; automatic reconnects never take
  over. Input aimed at a page that is no longer on screen is dropped, and
  input is applied in order through a bounded queue.
- Touch is single-finger (zoom has buttons). Copy, cut, and paste stay in the
  local input bar; select-all and undo go to the remote field.
- If the viewer server cannot start or stops, `/healthz` reports 503 and the
  supervisor exits so the container restarts.

Login preparation is bounded separately from user input: slot wait + one connection
budget per configured endpoint + two page budgets (target creation and navigation).
Each long operation observes stream disconnects and session cancellation (checked
every 250 ms). Browser cleanup and terminal-state writes have separate five-second
limits. The server rejects excess requests with gRPC `RESOURCE_EXHAUSTED`; clients
can retry after another login finishes. Pool size follows `IMAUTH_CDP_URLS` (one
active login per endpoint); the legacy TOML `max_pool_size` field does not provision
or limit Chrome containers.

A dropped CDP connection is reattached to the held slot and the same tab, preserving
in-progress form input and the viewer URL. If the browser process or target itself
is gone, the attempt fails. Login commits encrypted cookies and the terminal session state in one SQLite
transaction. A storage error or a deleted session rolls back the entire login
write; only a successful commit produces `Connected`.



## Running Multiple Instances on One Host

Assign ports in non-overlapping groups:

| Instance   | gRPC | viewer port |
| ---------- | ---- | ----------- |
| Instance A | 6100 | 6101        |
| Instance B | 6110 | 6111        |
| Instance C | 6120 | 6121        |

Update `.env` accordingly before starting each stack.

## Container Images

When published, container images use the version from `VERSION` without a leading
`v`:

| Image                       | Contents                               |
| --------------------------- | -------------------------------------- |
| `ghcr.io/lowapple/imauth`              | gRPC server + CLI (slim runtime)       |
| `ghcr.io/lowapple/imauth-chrome`       | Chromium + screencast viewer sidecar   |
| `ghcr.io/lowapple/imauth-chrome-proxy` | Authenticated browser viewer proxy     |

```bash
# Pull a specific release (or :latest)
docker pull ghcr.io/lowapple/imauth:0.10.0
docker pull ghcr.io/lowapple/imauth-chrome:0.10.0
docker pull ghcr.io/lowapple/imauth-chrome-proxy:0.10.0
```

Local image builds use the Makefile:

```bash
make docker              # build ghcr.io/lowapple/imauth
make docker-chrome       # build ghcr.io/lowapple/imauth-chrome
make docker-chrome-proxy # build ghcr.io/lowapple/imauth-chrome-proxy
make deploy-all     # buildx multi-arch build + push all images
```

## SDKs

Source lives in `sdk/python/` and `sdk/typescript/`.

### Python — install from a GitHub Release

The wheel is built (with proto stubs regenerated) and attached to each GitHub
Release, so install it directly without cloning or running `protoc`:

```bash
# Replace the tag/version with the one from the Releases page
pip install https://github.com/lowapple/imauth/releases/download/v0.10.0/imauth-0.10.0-py3-none-any.whl
```

```python
from imauth import ImauthClient
from imauth.models import Platform

client = ImauthClient("localhost:6100", api_key="<IMAUTH_API_KEY>")
for event in client.login(Platform.INSTAGRAM):
    print(event.status, event.viewer_url)  # open viewer_url to finish login
```

> Installing from source (`pip install "git+https://github.com/lowapple/imauth.git#subdirectory=sdk/python"`)
> is **not** supported: the generated `imauth/v1/*_pb2.py` stubs are gitignored
> and only produced during the release build. Use the published wheel instead.

#### CLI via `uvx`

The wheel ships an `imauth` console script, so you can drive the server from a
shell without installing anything permanently:

```bash
# Point uvx at the release wheel; everything after `imauth` is the CLI
WHL=https://github.com/lowapple/imauth/releases/download/v0.10.0/imauth-0.10.0-py3-none-any.whl

export IMAUTH_URL=localhost:6100
export IMAUTH_API_KEY=<key>

uvx --from "$WHL" imauth login --platform naver        # stream login events (JSON)
uvx --from "$WHL" imauth validate --platform naver     # exit 0 if signed in; "verified" says the provider answered
uvx --from "$WHL" imauth connections                   # status of all platforms
uvx --from "$WHL" imauth --help                         # full command list
```

`--server` / `--api-key` flags override the `IMAUTH_URL` /
`IMAUTH_API_KEY` env vars. For `creds-save`, prefer `IMAUTH_CRED_PASSWORD` over
`--password` so the secret never lands in your shell history.

### TypeScript

```bash
npm install   # from sdk/typescript/
```

## Provider onboarding recorder

Record a real login surface before adding a provider that imauth does not yet
support. The default opens an isolated, headed Chromium browser:

```bash
./scripts/provider-record \
  --url https://nid.naver.com/nidlogin.login \
  --domain naver.com
```

The installed Rust CLI exposes the same command and embeds the recorder, so a
source checkout is not required:

```bash
imauth provider record --url <https-login-url> --domain <provider-domain>
```

Node.js and npm are required. On first use, the CLI creates a versioned user
cache with Playwright 1.62.1 and Chromium. This cache is outside the repository.
Use `checkpoint <name>` while exercising login states, then `finish`; `abort`
keeps an incomplete capture. Pass `--cdp-url http://127.0.0.1:9222` to observe
an existing imauth/Chrome session. `--headless --auto-finish` is available for
non-interactive smoke checks.

Records are written to `datasource/records/<domain>-<timestamp>/`. The standard
record is deliberately small and sanitized-only: HTML checkpoints,
cookie/storage state, HAR, console warnings/errors, and a first-party JavaScript
URL/hash inventory. Automatic smoke checks keep one final checkpoint.

Use `--deep` only when that evidence cannot explain an authentication bug. Deep
mode additionally records raw values, screenshots, JavaScript bodies, and a
Playwright trace under the gitignored `raw/` directory. Only consider sanitized
artifacts, the manifest, report, and redaction report for Git, and only when
`readyForGit` is true after manual review. Enter credentials and 2FA values only
in the browser.

## Development

Provider onboarding evidence requirements are maintained in
[`.imrule/AGENTS.md`](.imrule/AGENTS.md).

Run `make install-hooks` once after cloning. The pre-commit hook runs `make quality`,
which checks Rust, Python SDK, and TypeScript SDK linting and formatting.
`make test` runs the Rust workspace and the Chrome runtime supervisor tests; install
pytest first, or run only the supervisor suite with `make test-chrome-runtime`.
