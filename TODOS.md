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

### Open the Novelpia login modal after navigation

**Priority:** P2

`Platform::Novelpia.login_url()` is `https://novelpia.com/login/`, but on
2026-11-30 that URL renders the home page; the login form is a hidden modal
(`#member_login_modal`, opened by `member_login_modal_on()`). The viewer user
has to tap the profile icon, then "로그인". Record the current login surface
with `./scripts/provider-record --url https://novelpia.com/login/ --domain
novelpia.com`, then either point the provider at a URL that opens the form or
open the modal after navigation, and repeat a real recording to verify.

**Noticed:** 2026-11-30 mobile viewer verification (desktop and phone layouts).

## Completed
