# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Changed
- Viewer typing happens in place: the bottom input bar is gone. An invisible real input lies over the remote field being edited, and the remote page draws the text, caret, and IME composition, so Korean ㅎ → 하 → 한 appears inside the login field as it is typed (`Input.imeSetComposition`, new `ime` viewer message, then `Input.insertText` to commit). The ⌫ ⇥ ↵ strip shows above the phone keyboard only while typing. Checked end to end against a real Chromium with a phone-emulated viewer (Korean composition, cancel, Backspace, password field) and with a desktop mouse viewer.

### Fixed
- `imauth validate` prints `Verified by provider`, so the CLI shows whether the provider answered or the result only reflects the stored cookie.

## [0.10.0] - 2026-12-01

### Added
- Keep-signed-in on login: after the login page loads, imauth turns on Naver's "로그인 상태 유지" (`#loginStay`, off by default) and keeps Munpia's "자동 로그인" (`#isAutoLogin`) on. Without it Naver's `NID_AUT`/`NID_SES` were browser-session cookies; the stored Naver session on the production server had already been rejected by Naver while `ValidateSession` still reported it valid.
- Provider session check: `ValidateSession` and `GetConnectionStatus` send one plain HTTP request with the stored cookies and read the provider's answer (Instagram/Threads `/accounts/edit/`, Naver `user2/help/myInfo`, Munpia login page redirect, Novelpia `const mem_no`). Verdicts for an unchanged session are cached for five minutes. If the provider cannot be reached the result falls back to the stored cookie. `ValidationResult` gains `verified` (Python `SessionValidation.verified`, TypeScript `SessionValidation.verified`).
- Session refresh: every `IMAUTH_SESSION_REFRESH_INTERVAL_SECS` (default 21600, `0` disables) the server checks each stored session and saves the cookies the provider sets, so reissued tokens and later expiries are kept. `Set-Cookie` lifetimes are capped at 400 days like Chromium.

## [0.9.2] - 2026-11-30

### Fixed
- iPhone: tapping a remote text field now raises the keyboard. iOS Chrome ignored `focus()` called from a canvas tap, so the keyboard appeared only after a second tap on the input bar and the screen jumped up. The viewer lays transparent real inputs over the page's text fields (positions sent by the server every 0.7 s, only visible and topmost fields), so the tap lands on a real input; focus then moves to the input bar.
- Choosing another tab in the tab menu froze the picture on the old tab: Chromium does not paint background tabs. The viewer now brings the shown tab to the front.
- The top bar no longer overflows when the tab menu is shown (the status text hides, buttons narrow on phones), so −, the zoom label, and + stay on screen.

## [0.9.1] - 2026-11-30

### Changed
- Viewer zoom defaults to auto fit: pages wider than the screen (Munpia 480 px, Instagram 463 px on a 375 px phone) are laid out at their content width and shrunk to fit, so they are no longer cut off and no longer slide sideways when a field takes focus. −/+ still set a fixed zoom; tapping the label returns to auto.
- Novelpia logins open the login dialog right after the page loads. `novelpia.com/login/` renders the home page and the email form is the `#member_login_modal` dialog, so imauth calls the page's `member_login_modal_on()` once (best effort; a failure only logs a warning). `PageDriver` gains `run_script`.

## [0.9.0] - 2026-11-30

### Changed
- Version 0.9.0. README install links and the TypeScript package repository now point to `github.com/lowapple/imauth` (the old `imyounjs/imauth` links returned 404), and the TypeScript lockfile version matches the package.
- **Breaking (chrome image):** the Kasm desktop is replaced by a CDP screencast viewer. The chrome image is now `debian:bookworm-slim` with Chromium on a bare Xvfb display (about 430 MB instead of 1.13 GB, no xfce or KasmVNC). The viewer URL is unchanged, but the page now adapts to the device: phones get an emulated mobile screen with touch input, desktops get a desktop-sized page, and text goes through a real input field so Korean IME, paste, and one-time-code autofill work.
- **Breaking (deploy):** the Chromium profile moved from `/home/kasm-user/.config/chromium` to `/home/imauth/.config/chromium` (same UID 1000). Update the chrome volume target. `VNC_RESOLUTION`, `VNC_PW`, and the other Kasm variables are gone; `BROWSER_WINDOW_SIZE` sets the idle window size. Chromium moves from 139 to the current Debian build, so back up the profile before upgrading if a rollback to the Kasm image may be needed.
- The viewer proxy no longer adds the Kasm-only `?enable_webp=0` redirect, and its CSP drops `'unsafe-eval'`, `'unsafe-inline'` styles, and blob workers.
- `docker-compose.dev.yml` builds the chrome image instead of embedding a copy of the Kasm startup and CDP relay.
- The viewer checks the full WebSocket origin (scheme, host, port) against `VIEWER_ALLOWED_ORIGINS`; the proxy forwards `Host` with its port and drops client `X-Forwarded-Host`, and its CSP limits `connect-src` to `'self'`.
- The viewer applies input in order through a bounded queue, drops input aimed at a page no longer on screen, streams one frame at a time with explicit acknowledgements, follows popups that start as `about:blank`, lets only one viewer drive the browser, sends spec-compliant single-finger touch events, splits long deletes and pastes, and keeps copy/paste local. A viewer that fails to start or stops makes `/healthz` return 503 and restarts the container.
- Container images now publish to `ghcr.io/lowapple` (replacing `docker.lowapple.io`). Update pull sources and image references accordingly.


## [0.8.1] - 2026-10-01

### Fixed
- Chromium 139가 HTTP/1.0 CDP 준비 요청을 거부해 브라우저 로그인이 시작되지 않던 문제를 수정했다.
- 다른 사이트의 PWA에서 연 로그인 뷰어가 인증 쿠키를 유지하지 못해 403을 표시하던 문제를 수정했다.

## [0.8.0] - 2026-09-08

### Added
- Chrome now starts on demand. The sidecar boots only a small CDP supervisor; the first login starts Chromium, KasmVNC, and the desktop, and the desktop stops after the last connection idles out (`IMAUTH_BROWSER_IDLE_TIMEOUT_SECS`, default 60s). Idle memory drops from a full desktop to near zero. New tunables: `IMAUTH_BROWSER_ACQUIRE_TIMEOUT_SECS`, `IMAUTH_CDP_CONNECT_TIMEOUT_SECS`, `IMAUTH_PAGE_TIMEOUT_SECS`, `IMAUTH_LOGIN_TIMEOUT_SECS`, `IMAUTH_MAX_PENDING_LOGINS`.
- Login lifecycle is bounded end to end: slot waits, page operations, user input, and cleanup each have deadlines, and excess concurrent logins are rejected with gRPC `RESOURCE_EXHAUSTED` instead of queueing forever.
- Login cookies and the terminal session state now commit in one SQLite transaction. A storage error or a deleted session rolls back the whole login; only a successful commit reports `Connected`.
- A dropped CDP connection reattaches to the held slot and the same tab, preserving in-progress form input and the viewer URL.

### Fixed
- A failed browser reconnect no longer strands the previous login tab inside the shared browser. Cleanup opens a throwaway connection solely to close the owned target, and the close finishes even when the caller's timeout has already fired.
- The Chrome runtime adopts a surviving browser instead of deleting the profile's `Singleton*` locks and starting a second desktop when the supervisor died but Chromium lived (the OOM-kill scenario).
- Login cookie persistence no longer races the user-login deadline; the commit gets its own bounded window with post-timeout reconciliation, so cookies can no longer land under a session marked failed.
- Browser shutdown signals only the desktop's process tree instead of every process owned by `kasm-user`.
- Relay requests share one browser startup and fail fast during outages instead of each queued request restarting the desktop serially.
- Connecting to a browser slot no longer waits on unrelated tabs that closed before becoming ready.
- CLI help no longer prints API key environment variable values.
- CI: the chrome runtime supervisor tests now run on every push and PR; the release workflow installs pytest/anyio for the Python SDK check, keeps the basedpyright baseline, and allows `result_large_err` in generated proto stubs.

### Changed
- CLI channel commands moved into exclusive command branches; invalid-platform errors are centralized in the server.
- TypeScript SDK gRPC serialization adapters simplified; Python SDK optional-RPC error handling deduplicated (sync and async clients).
- Documented the Chrome memory diagnosis and the on-demand startup design in `docs/`.
- Agent guidance and ponytail skills are now managed via imrule.

### Removed
- Unused direct Rust dependencies.
- Docker Hub publish step from the release workflow (images publish to `docker.lowapple.io`).

## [0.7.1] - 2026-08-27

### Fixed
- Novelpia browser login now recognizes a standard authenticated session from
  `USERKEY`, `LOGINKEY`, and `ISLOGIN=1`, while still accepting `AUTOLOGIN` and
  rejecting anonymous bootstrap cookies.

## [0.7.0] - 2026-08-25

### Added
- `PLATFORM_NOVELPIA` (4): browser-driven login for Novelpia. `LOGINKEY` is the session cookie — Apple sign-in sessions never issue `ISLOGIN`.
- `PLATFORM_MUNPIA` (5): browser-driven login for Munpia. `TOKEN` is the session cookie. Tag 4 is left for Novelpia.
- Opt-in gRPC TLS: the server can serve TLS directly, and both SDKs open secure channels (custom CA, server name override).
- Cookies are encrypted at rest (AES-256-GCM) inside the SQLite store.
- `imauth provider record`: a local browser recorder that captures provider login flows and emits sanitized, reviewable artifacts for onboarding new platforms.
- CLI commands for listing and managing login sessions.

### Changed
- Container images now publish to `docker.lowapple.io` (replacing the Docker Hub `imyounjs` namespace). Update pull sources and image references accordingly.
- Viewer security hardened: remote access requires authorization, ports default to loopback-only, compose fails closed on invalid configuration, and viewer URLs are never reused across sessions.
- Dropped dormant auth infrastructure and the screenshot event field from the login flow.

### Fixed
- Login stops promptly after a session is cancelled instead of polling to timeout.
- Browser slot acquisition and cookie polling are time-bounded; stuck logins now fail with an error.
- Cookie expiry and export domains are validated, and storage rejects invalid session state transitions.
- `GetStatus` surfaces cookie repository errors instead of masking them.
- Updated-cookie API responses are normalized across platforms.
- Viewer streams render reliably again (WebP frame decoding disabled).
- Docker: the Chrome relay listener is probed before routing traffic, and the server image includes the recorder scripts.
- Python/TypeScript SDK packaging: generated protobuf modules ship correctly, wire types match the proto definitions, and RPC errors map to typed client exceptions.

## [0.6.0] - 2026-06-29

### Added
- Containerized KasmVNC Chromium browser images (`imyounjs/imauth-chrome`) for the login viewer, with faster multiplatform deploy.

### Changed
- Container images now publish to Docker Hub under the `imyounjs` namespace (`imyounjs/imauth`, `imyounjs/imauth-chrome`); GHCR publishing removed from the release pipeline.
- `docker-compose.yml`/`docker-compose.dev.yml`: parameterized data root (`IMAUTH_DATA_ROOT`) and renamed viewer port vars to `IMAUTH_NOVNC_PORT_*`. noVNC auth stays disabled, so `IMAUTH_VNC_PASSWORD` can be left empty for immediate login.
- **Breaking (config):** renamed environment variables — `IMAUTH_SERVER_ADDRESS` → `IMAUTH_URL`, `IMAUTH_SERVER_HOSTNAME` → `IMAUTH_HOSTNAME`, `IMAUTH_GRPC_HOST_PORT` → `IMAUTH_HOSTPORT`. Update your `.env` accordingly.
- Reduced the default Chrome instance count from 3 to 1 (single shared browser); container/compose project renamed to `service-imauth`.

### Removed
- **Breaking (config):** `IMAUTH_METRICS_PORT` removed and the metrics server disabled.
- **Breaking (config):** `IMAUTH_VNC_PASSWORD` removed; the VNC password is now fixed in the image (noVNC auth stays disabled).

### Fixed
- Login: reconnect the CDP WebSocket after repeated cookie-poll errors (`ResetWithoutClosingHandshake`). The dead connection no longer strands an otherwise-successful user login until timeout; a fresh page on the login URL still sees the persisted session cookie, and the user's login tab is never closed on reconnect.

## [0.5.0] - 2026-06-05

### Removed
- **Breaking:** PostgreSQL storage backend and all related adapters (`PostgresCookieRepository`, `PostgresCredentialRepository`, `PostgresSessionRepository`, `PostgresRefreshTokenRepository`). The project now uses SQLite exclusively. Remove `IMAUTH_DATABASE_URL` from your environment; data is stored in `data_dir/imauth.db`.

### Changed
- `sqlx` workspace dependency no longer enables the `postgres` feature.
- `docker-compose.yml` no longer includes a `postgres` service.
- CI workflow no longer spins up a PostgreSQL service container.

## [0.4.1] - 2026-06-05

### Added
- Python SDK CLI: the `imauth` package now ships an `imauth` console script (`imauth login|status|cancel|cookies|validate|connections|export-netscape|creds-*`), runnable directly via `uvx --from <wheel-url> imauth ...`. Connection defaults read from `IMAUTH_URL` / `IMAUTH_API_KEY`.

### Changed
- Release pipeline publishes Docker images to GHCR (`imauth`, `imauth-chrome`) and attaches the Python wheel to the GitHub Release.

## [0.4.0] - 2026-06-05

### Added
- User-driven login model: the server opens a browser via noVNC and returns a `viewer_url` so operators can log in themselves. Replaces the previous automated credential-stuffing approach with a more reliable human-in-the-loop flow.
- Naver platform support: full login URL, cookie domains (`.naver.com`, `.nid.naver.com`), session cookie (`NID_AUT`), and domain-scoped cookie filtering.
- PostgreSQL storage backend: `PostgresCookieRepository`, `PostgresCredentialRepository`, `PostgresSessionRepository`, and `PostgresRefreshTokenRepository` with parameterized queries, ON CONFLICT upserts, and automatic schema migrations. Configure via `IMAUTH_DATABASE_URL`; falls back to SQLite when unset.
- Environment-only configuration: `Config::from_env()` reads all settings from `IMAUTH_*` env vars. Removed TOML config dependency — operators configure with `.env` or environment only.
- Prometheus metrics endpoint: `/metrics` on a configurable port (default 9090). Tracks gRPC call outcomes and browser pool wait times.
- gRPC health check: `tonic-health` reporter so Kubernetes probes work without auth.
- `PooledBrowserFactory` with per-slot semaphores, DNS resolution for Chromium 131+ CDP Host-header rejection, and noVNC viewer URL per slot.
- Chromiumoxide vendored patch in `patches/` with protocol and SDK updates, wired via `.cargo/config.toml` patch replacement.
- Docker Compose CDP connectivity: `Dockerfile.chrome` with Xvfb + x11vnc + noVNC + socat for Chromium 131+ cross-container CDP access.
- `.env.template` with all available `IMAUTH_*` variables documented.

### Changed
- **Breaking (proto):** `LoginRequest` no longer accepts `username`/`password` fields. `Submit2Fa` and `SubmitCaptcha` RPCs removed from the service definition. `SessionState` simplified from `NeedsCreds`/`Needs2Fa`/`NeedsCaptcha` to a single `WaitingForUser` state. `AuthEvent` now includes `viewer_url` and `session_id` fields.
- **Breaking (CLI):** `login` command no longer takes `--username`/`--password`/`--2fa` flags. Instead, it prints the noVNC viewer URL and streams status until the user completes login in the browser.
- `PageDriver` trait simplified: removed `find_element`, `fill_input`, `click_element`, `click_element_text`, `press_enter`, `get_page_text` (automation methods). Added `close` for user-driven flow.
- gRPC methods now record metrics before error mapping so both success and failure paths are counted.
- SDKs updated for proto v0.3.0.0: Python and TypeScript clients handle the new `viewer_url` field and removed RPCs.
- Config default gRPC port changed from 50051 to 6100.
- Deleted `config/imauth.example.toml` (replaced by `.env.template`).

### Fixed
- Docker Compose CDP connectivity for Chromium 131+: Chrome binds CDP to 127.0.0.1 only, so a socat proxy forwards external 9222 to internal 9223.
- Python/TS SDK stale client references synced with proto v0.3.0.0 field names.

## [0.3.0.0] - 2026-05-16

### Added
- Python SDK API key support: pass `api_key=...` to `ImauthClient` / `AsyncImauthClient` to attach `authorization: Bearer <key>` to every call. Same parameter on TypeScript `new ImauthClient(addr, { apiKey })`. Without this, SDK clients couldn't reach an authenticated server.
- Python and TypeScript SDK wrappers for the previously missing RPCs: `submit_captcha`, `get_status`, `cancel`, `update_cookies`, `validate_session`, `delete_credentials`. SDKs can now drive every endpoint the server exposes.
- `AuthEvent.session_id` field in Python SDK and TS SDK, populated from the proto's `session_id`. Callers can now chain `Login` → `Submit2FA` / `Cancel` / `GetStatus` without losing the session token.
- `SessionBrowserRegistry` in `imauth-core`: binds `session_id` to the exact browser+page that ran `Login`, so `Submit2FA` types codes into the right tab even with concurrent logins. Previously the browser pool could return any browser, risking cross-session credential leaks.
- `ports/clock.rs` with `Clock` trait + `SystemClock` impl + `MockClock` test helper, restoring the port that was lost when NATS/refresh were removed in 0.2.0.0.
- `imauth-server::auth` module exposing `auth_interceptor` + `normalize_api_key` so the integration test exercises the same constant-time comparison and whitespace handling as the binary.
- `dotenvy::dotenv()` load on the imauth-server binary (matches the CLI). Operators get identical `.env` behavior on both binaries instead of silent asymmetry.
- Tests: 14 new SDK mock tests for `client.py`/`async_client.py`/`client.ts`; 13 gRPC converter tests in `grpc.rs`; 10 config tests; 8 server auth-interceptor tests; 4 snapshot-redaction tests; ActiveSessionRegistry tests covering register/take/discard/replace; plus regression tests for `proto_cookie_from`, browser-binding orphan handling, login send-failure logging, and session-create-failure event shape.

### Changed
- **Breaking (TypeScript SDK):** `submit2FA`, `getStatus`, `cancel`, and credential calls now send proto fields in snake_case (`session_id`, `twofa_method`) to match `proto-loader` `keepCase: true`. The previous camelCase keys were silently dropped on the wire, so any caller upgrading from 0.1.0 must regenerate or re-test against the server. Submit2FA was 100% broken before this fix.
- **Breaking (Python SDK):** `AuthEvent` adds a `session_id` field; helpers moved to `imauth._converters`. The leading-underscore aliases in `client.py` / `async_client.py` remain for backward-compat with mock-based tests.
- gRPC `Login` server now runs with `Server::serve_with_shutdown` so SIGTERM/Ctrl-C drains in-flight streams instead of leaking browser-pool permits.
- Login use case wires `tx.is_closed()` checks between every phase (browser acquire, page open, driver.login) and logs when an event drops because the client disconnected — previous code silently swallowed the failure and kept driving Chromium.
- `Session::new` when the DB write fails now emits a Final event with an empty `session_id` (instead of a fresh UUID that never persisted) so callers can distinguish "never created" from "created then failed".
- SQLite db dir and `.db`/`-wal`/`-shm` files now created with mode `0o700` / `0o600`. Defends encrypted credentials and cookies against other host UIDs when `/data` is bind-mounted.
- Pinned `selenium/standalone-chromium` Docker image to `131.0` so Chromium / CDP / login selectors don't shift under `:latest` upstream drift.
- Removed vestigial `imauth-core` dependency from `imauth-cli` (CLI is a pure tonic client; the dep was inherited from the pre-hexagonal layout).
- `ChromiumOxideBrowserSession::inner` now returns `Result<&Browser>` instead of panicking via `expect()`, surfacing pool-state bugs through the normal `ImauthError` path so a future code path can't accidentally panic inside a spawned task and orphan a permit.
- Cleaned up obsolete `#[allow(unused_imports)]` on `SqliteSessionRepository` and `SqliteRefreshTokenRepository`.

### Fixed
- Python SDK `client.py`/`async_client.py` referenced `Submit2FaRequest` (lowercase `a`) but the proto exports `Submit2FARequest` — every `submit_2fa()` call against a real server was `AttributeError`-ing. Fixed both clients to use the correct name.
- Python SDK `get_status()` used `isinstance(resp.status, str)` to decide between the enum lookup and an `IDLE` fallback; the proto returns an `int`, so the conditional was always false and `get_status` always returned `IDLE` regardless of the real session state. Replaced with the shared `_STATUS_MAP` int→`AuthStatus` translation in both sync and async clients.
- `UpdateCookiesRequest` proto skipped field tag 1 with no `reserved` clause — a future schema change could have silently mis-parsed against older clients. Added `reserved 1;`.
- Python SDK `get_credentials` already mapped `NOT_FOUND` to `None`; new `delete_credentials` and `cancel` follow the same idempotent pattern.

### Security
- Closed cross-session 2FA tab-poisoning risk in Submit2FA (see SessionBrowserRegistry above).
- Tightened SQLite database file permissions to 0600.
- Pinned Docker base image to avoid silent Chromium upgrades changing login selectors mid-deploy.

## [0.2.0.0] - 2026-05-15

### Added
- API key authentication for gRPC services via `--api-key` flag or `IMAUTH_API_KEY` env var on both server and CLI; requests authenticate with `Authorization: Bearer <key>` or `x-api-key` metadata
- Tests covering API key rejection for missing/wrong keys, acceptance for valid keys, and rejection of empty/whitespace keys
- `IMAUTH_API_KEY` wired into `docker-compose.yml` so the default deploy can require auth

### Changed
- **Breaking:** Encryption key is now required. Server refuses to start without `IMAUTH_ENCRYPTION_KEY` (or `[security].encryption_key`); the previous fallback to a process-lifetime random key has been removed
- gRPC errors no longer leak internal error detail to clients — internal errors are logged server-side and returned as generic "Internal server error"
- Chrome CDP CORS restricted from `*` to `http://localhost:50051`; the public CDP port (9222) is no longer exposed by docker-compose
- `/data` directory in container hardened with `chmod 700`
- API key comparison uses constant-time equality (`subtle::ConstantTimeEq`) to avoid timing side channels
- Empty or whitespace-only `IMAUTH_API_KEY` is now treated as unset rather than accepted as a valid bearer token

### Fixed
- Handle transient page context errors in Chrome driver and switch to CDP-native typing for more reliable input
- Login stream now emits a terminal `Failed` event when session creation fails, instead of closing silently with an empty stream
- `scripts/chrome-entrypoint.sh` TERM/INT trap previously passed quote-escaped strings to `kill`, leaving processes to be killed by Docker SIGKILL on shutdown

## [0.1.0.0] - 2026-05-12

### Added
- Extract shared protobuf stubs into new `imauth-proto` crate for reuse across server and CLI
- Server integration tests for cookie and credential CRUD operations
- TypeScript SDK jest test infrastructure and initial client tests
- Chrome entrypoint script for Docker container CDP proxy setup

### Changed
- Refactor core to hexagonal architecture with explicit domain, ports, adapters, and application layers
- Update `LoginUseCase` to support multiple platform drivers via `HashMap<Platform, Arc<dyn PlatformDriver>>`
- Return cookies directly from login and 2FA flows instead of storing in session state
- Centralize gRPC error mapping with `map_auth_err` helper
- Replace Docker `alpine-chrome` with `selenium/standalone-chromium` for better stability

### Removed
- NATS queue infrastructure (adapter, domain models, ports, and configuration)
- Per-crate protobuf generation (`build.rs` and `generated/mod.rs` in CLI and server)
- `refresh` application use case
- `natsonly.example.toml` configuration file
