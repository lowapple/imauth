# TODOS

## Browser / Login Lifecycle

### Un-ignore the real-CDP reconnect test in CI

**Priority:** P1

`real_cdp_reconnect_preserves_owned_target_and_close_removes_it` in
`crates/imauth-core/src/adapters/chromiumoxide/browser_factory.rs` is marked
`#[ignore = "requires an isolated real Chromium CDP endpoint"]`, so the reconnect
and target-cleanup behavior — the code path behind the 2026-09-08 pre-landing
fixes (reconnect-to-close, detached cleanup) — has no CI gate. Add a Chromium
service to the CI workflow and run this test there, or split the CDP operations
behind a fakeable adapter so the behavior is covered by deterministic tests.

**Noticed:** 2026-09-08 /ship pre-landing review on `develop`.

### Bind the viewer to one login

**Priority:** P2

The viewer URL carries one static `IMAUTH_VIEWER_TOKEN` for every login, and
the proxy turns it into a long-lived cookie. A viewer opened for an earlier
login therefore also sees and drives a later login in the same browser slot
(same behavior as the Kasm viewer it replaced). Issue a per-login viewer
credential from the server (in the `viewer_url`), have the chrome viewer
accept it only while that login is active and only for its tab and popups,
and close open viewer WebSockets when the login ends.

**Noticed:** 2026-11-30 cross-review of the mobile viewer (Codex).

## Completed

- **Open the Novelpia login modal after navigation** (2026-11-30): `Platform::login_page_script` runs `member_login_modal_on()` after the login page loads.
