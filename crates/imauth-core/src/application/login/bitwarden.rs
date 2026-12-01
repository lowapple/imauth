use crate::config::BitwardenConfig;
use crate::domain::auth::{classify_auth_state, AuthCheckpoint};
use crate::domain::browser_fetch::{parse_challenge, ChallengeKind, CHALLENGE_SCRIPT};
use crate::domain::session::Cookie;
use crate::domain::Platform;
use crate::ports::browser::PageDriver;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

pub(super) const AUTOMATIC_TIMEOUT: Duration = Duration::from_secs(35);
/// Automatic Turnstile clicks before the delayed Cineaste form is left to the viewer.
const BOT_CHECK_CLICKS: u32 = 2;
/// How long one Turnstile click gets to pass before the next one.
const BOT_CHECK_SETTLE: Duration = Duration::from_secs(8);
const POLL: Duration = Duration::from_millis(400);
const ACTION: &str = include_str!("bitwarden.js");

#[derive(Deserialize)]
struct Item {
    login: Login,
}

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
    #[serde(default)]
    totp: Option<String>,
}

async fn bw(executable: &Path, args: &[&str], id: &str) -> Option<Vec<u8>> {
    let mut command = Command::new(executable);
    if let Some(path) = std::env::var_os("IMAUTH_BW_SESSION_FILE") {
        let session = tokio::fs::read_to_string(path).await.ok()?;
        let session = session.trim();
        if session.is_empty() {
            return None;
        }
        command.env("BW_SESSION", session);
    }
    command
        .args(args)
        .arg(id)
        .arg("--nointeraction")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(8), command.output())
        .await
        .ok()?
        .ok()?;
    output.status.success().then_some(output.stdout)
}

async fn action(page: &dyn PageDriver, args: Value) -> crate::Result<String> {
    // Runtime errors from this command must never include the expression.
    page.login_action(&format!("{ACTION}({args})")).await
}

pub(super) async fn attempt(
    config: &BitwardenConfig,
    platform: Platform,
    page: &dyn PageDriver,
) -> crate::Result<Option<Vec<Cookie>>> {
    attempt_with_bw(config, platform, page, Path::new("bw")).await
}

async fn attempt_with_bw(
    config: &BitwardenConfig,
    platform: Platform,
    page: &dyn PageDriver,
    executable: &Path,
) -> crate::Result<Option<Vec<Cookie>>> {
    let name = platform.as_str();
    let Some(id) = config.items.get(name) else {
        return Ok(None);
    };
    let fields = match platform {
        Platform::Munpia => ["#username", "#password"],
        Platform::Instagram | Platform::Threads => ["input[name=username]", "input[name=password]"],
        Platform::Cineaste => ["#login_id", "#login_pw"],
        // The form lives in the #member_login_modal dialog that
        // Platform::login_page_script opens.
        Platform::Novelpia => ["#login_box input[name=email]", "#login_box input[name=wd]"],
        _ => return Ok(None),
    };
    let Ok(id) = uuid::Uuid::parse_str(id) else {
        return Ok(None);
    };
    let login_url = platform.login_url();
    let inspect = json!({
        "loginUrl": login_url, "mode": "inspect", "munpia": platform == Platform::Munpia,
        "cineaste": platform == Platform::Cineaste,
        "novelpia": platform == Platform::Novelpia,
    });
    // An existing Chromium session can redirect away from the login form.
    if matches!(
        action(page, inspect.clone()).await.as_deref(),
        Ok("complete")
    ) {
        if let AuthCheckpoint::Connected(cookies) =
            classify_auth_state(page.get_cookies().await?, platform)
        {
            return Ok(Some(cookies));
        }
    }
    let id = id.to_string();
    let Some(raw) = bw(executable, &["get", "item"], &id).await else {
        return Ok(None);
    };
    let Ok(item) = serde_json::from_slice::<Item>(&raw) else {
        return Ok(None);
    };
    let Login {
        username,
        password,
        totp,
    } = item.login;
    if username.is_empty() || password.is_empty() {
        return Ok(None);
    }
    let allow_otp = totp.is_some_and(|seed| !seed.is_empty());
    let login = json!({
        "loginUrl": login_url, "mode": "login", "fields": fields,
        "username": username, "password": password,
        "cineaste": platform == Platform::Cineaste,
    });
    // These forms appear after the page loads (Cineaste's after the
    // Turnstile check, Novelpia's in a dialog), so wait for them.
    let submitted = if matches!(platform, Platform::Cineaste | Platform::Novelpia) {
        submit_when_ready(page, &login).await
    } else {
        action(page, login).await? == "submitted"
    };
    if !submitted {
        return Ok(None);
    }

    let mut otp_attempted = false;
    let mut password_change_deferred = false;
    loop {
        let state = match action(page, inspect.clone()).await {
            Ok(state) => state,
            Err(_) => {
                // Navigation replaces the JavaScript context while the page redirects.
                tokio::time::sleep(Duration::from_millis(400)).await;
                continue;
            }
        };
        if state == "challenge" {
            return Ok(None);
        }
        // An alert after the submission is not proof of a rejection: Novelpia
        // greets a successful login with one. The session cookie decides.
        if state == "complete" || state == "rejected" {
            if let AuthCheckpoint::Connected(cookies) =
                classify_auth_state(page.get_cookies().await?, platform)
            {
                return Ok(Some(cookies));
            }
            if state == "rejected" {
                return Ok(None);
            }
        }
        if state == "otp" && !otp_attempted {
            if !allow_otp {
                return Ok(None);
            }
            let Some(raw) = bw(executable, &["get", "totp"], &id).await else {
                return Ok(None);
            };
            let Ok(code) = std::str::from_utf8(&raw) else {
                return Ok(None);
            };
            let code = code.trim();
            if !(6..=8).contains(&code.len()) || !code.bytes().all(|digit| digit.is_ascii_digit()) {
                return Ok(None);
            }
            otp_attempted = true;
            if action(
                page,
                json!({"loginUrl": login_url, "mode": "otp", "code": code}),
            )
            .await?
                != "submitted"
            {
                return Ok(None);
            }
        }
        if state == "password-change" && !password_change_deferred {
            password_change_deferred = true;
            if action(page, json!({"loginUrl": login_url, "mode": "defer"})).await? != "submitted" {
                return Ok(None);
            }
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Submits once a delayed login form appears; the caller's deadline bounds the
/// wait. Cineaste shows its form only after the site-wide Turnstile check, so
/// the checkbox is clicked a limited number of times. `false` leaves the login
/// to the viewer (an image puzzle, reCAPTCHA, or no pass after the clicks).
async fn submit_when_ready(page: &dyn PageDriver, login: &Value) -> bool {
    let mut clicks = 0;
    let mut last_click: Option<tokio::time::Instant> = None;
    loop {
        // The page reloads when Turnstile passes, which replaces the
        // JavaScript context; an evaluation error only means "try again".
        if let Ok(status) = action(page, login.clone()).await {
            if status == "submitted" {
                return true;
            }
        }
        let challenge = match page.evaluate_json(CHALLENGE_SCRIPT).await {
            Ok(json) => parse_challenge(&json).ok().flatten(),
            Err(_) => None,
        };
        if let Some(challenge) = challenge {
            if challenge.kind != ChallengeKind::Turnstile || challenge.puzzle {
                return false;
            }
            if last_click.is_none_or(|at| at.elapsed() >= BOT_CHECK_SETTLE) {
                if clicks >= BOT_CHECK_CLICKS {
                    return false;
                }
                if page.click_at(challenge.x, challenge.y).await.is_ok() {
                    clicks += 1;
                    last_click = Some(tokio::time::Instant::now());
                }
            }
        }
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::ports::browser::MockPageDriver;
    use std::os::unix::fs::PermissionsExt;

    fn settings() -> BitwardenConfig {
        BitwardenConfig {
            items: [("instagram".into(), uuid::Uuid::nil().to_string())].into(),
        }
    }

    #[tokio::test]
    async fn registered_vault_item_supplies_totp_after_the_browser_requests_it() {
        let directory = tempfile::tempdir().unwrap();
        let cli = directory.path().join("bw");
        std::fs::write(
            &cli,
            r#"#!/bin/sh
[ "$1" = get ] && [ "$3" = 00000000-0000-0000-0000-000000000000 ] && [ "$4" = --nointeraction ] || exit 1
case "$2" in
  item) printf '%s\n' '{"login":{"username":"test-user","password":"test-password","totp":"test-seed"}}';;
  totp) printf '%s\n' '018429';;
  *) exit 1;;
esac
"#,
        )
        .unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();

        let mut page = MockPageDriver::new();
        let mut sequence = mockall::Sequence::new();
        for (mode, reply) in [
            (r#""mode":"inspect""#, "waiting"),
            (r#""mode":"login""#, "submitted"),
            (r#""mode":"inspect""#, "otp"),
            (r#""code":"018429""#, "submitted"),
            (r#""mode":"inspect""#, "complete"),
        ] {
            page.expect_login_action()
                .withf(move |expression| {
                    expression.contains(mode) && !expression.contains("test-seed")
                })
                .times(1)
                .in_sequence(&mut sequence)
                .returning(move |_| Ok(reply.to_string()));
        }
        page.expect_get_cookies()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|| {
                Ok(vec![Cookie {
                    name: "sessionid".into(),
                    value: "fixture".into(),
                    domain: ".instagram.com".into(),
                    path: "/".into(),
                    expires: None,
                    http_only: true,
                    secure: true,
                }])
            });

        let cookies = attempt_with_bw(&settings(), Platform::Instagram, &page, &cli)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cookies.len(), 1);
    }

    fn fake_cli(directory: &Path) -> std::path::PathBuf {
        let cli = directory.join("bw");
        std::fs::write(
            &cli,
            r#"#!/bin/sh
[ "$1" = get ] && [ "$2" = item ] && [ "$4" = --nointeraction ] || exit 1
printf '%s\n' '{"login":{"username":"test-user","password":"test-password"}}'
"#,
        )
        .unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        cli
    }

    fn cineaste() -> BitwardenConfig {
        BitwardenConfig {
            items: [("cineaste".into(), uuid::Uuid::nil().to_string())].into(),
        }
    }

    #[tokio::test]
    async fn cineaste_passes_turnstile_then_submits_the_delayed_form() {
        let directory = tempfile::tempdir().unwrap();
        let cli = fake_cli(directory.path());
        let mut page = MockPageDriver::new();
        let mut sequence = mockall::Sequence::new();
        page.expect_login_action()
            .withf(|e| e.contains(r#""mode":"inspect""#) && e.contains(r#""cineaste":true"#))
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| Ok("waiting".into()));
        // Bot check page: no form yet, one click on the Turnstile box.
        page.expect_login_action()
            .withf(|e| e.contains(r#""mode":"login""#) && e.contains("#login_id"))
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| Ok("waiting".into()));
        page.expect_evaluate_json()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| {
                Ok(r#"{"kind":"turnstile","solved":false,"puzzle":false,"x":30,"y":40}"#.into())
            });
        page.expect_click_at()
            .withf(|x, y| *x == 30.0 && *y == 40.0)
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_, _| Ok(()));
        // The pass reloads the page; the evaluation fails once, then the form is there.
        page.expect_login_action()
            .withf(|e| e.contains(r#""mode":"login""#))
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| Err(crate::ImauthError::Browser("context replaced".into())));
        page.expect_evaluate_json()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| Ok("null".into()));
        page.expect_login_action()
            .withf(|e| e.contains(r#""mode":"login""#) && e.contains(r#""cineaste":true"#))
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| Ok("submitted".into()));
        page.expect_login_action()
            .withf(|e| e.contains(r#""mode":"inspect""#))
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| Ok("complete".into()));
        page.expect_get_cookies()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|| {
                Ok(vec![Cookie {
                    name: "a3e94372a6379bc1ae3698dfdf38595b".into(),
                    value: "fixture".into(),
                    domain: ".cineaste.co.kr".into(),
                    path: "/".into(),
                    expires: None,
                    http_only: false,
                    secure: false,
                }])
            });

        let cookies = attempt_with_bw(&cineaste(), Platform::Cineaste, &page, &cli)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cookies.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn cineaste_bot_check_leaves_image_puzzles_and_stubborn_checks_to_the_viewer() {
        let login = json!({"mode": "login", "cineaste": true});

        let mut puzzle = MockPageDriver::new();
        puzzle
            .expect_login_action()
            .returning(|_| Ok("waiting".into()));
        puzzle.expect_evaluate_json().returning(|_| {
            Ok(r#"{"kind":"recaptcha","solved":false,"puzzle":true,"x":1,"y":2}"#.into())
        });
        puzzle.expect_click_at().never();
        assert!(!submit_when_ready(&puzzle, &login).await);

        let mut stubborn = MockPageDriver::new();
        stubborn
            .expect_login_action()
            .returning(|_| Ok("waiting".into()));
        stubborn.expect_evaluate_json().returning(|_| {
            Ok(r#"{"kind":"turnstile","solved":false,"puzzle":false,"x":1,"y":2}"#.into())
        });
        stubborn.expect_click_at().times(2).returning(|_, _| Ok(()));
        let started = tokio::time::Instant::now();
        assert!(!submit_when_ready(&stubborn, &login).await);
        assert!(started.elapsed() >= BOT_CHECK_SETTLE * 2);
    }

    #[tokio::test]
    async fn cineaste_rejected_password_goes_to_the_viewer() {
        let directory = tempfile::tempdir().unwrap();
        let cli = fake_cli(directory.path());
        let mut rejected = MockPageDriver::new();
        let mut sequence = mockall::Sequence::new();
        for (mode, reply) in [
            (r#""mode":"inspect""#, "waiting"),
            (r#""mode":"login""#, "submitted"),
            (r#""mode":"inspect""#, "rejected"),
        ] {
            rejected
                .expect_login_action()
                .withf(move |e| e.contains(mode))
                .times(1)
                .in_sequence(&mut sequence)
                .returning(move |_| Ok(reply.to_string()));
        }
        rejected
            .expect_get_cookies()
            .times(1)
            .returning(|| Ok(vec![]));
        assert!(
            attempt_with_bw(&cineaste(), Platform::Cineaste, &rejected, &cli)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn novelpia_waits_for_its_dialog_and_accepts_its_greeting_alert() {
        let directory = tempfile::tempdir().unwrap();
        let cli = fake_cli(directory.path());
        let bitwarden = BitwardenConfig {
            items: [("novelpia".into(), uuid::Uuid::nil().to_string())].into(),
        };
        let mut page = MockPageDriver::new();
        let mut sequence = mockall::Sequence::new();
        for (mode, reply) in [
            (r#""mode":"inspect""#, "waiting"),
            ("#login_box input[name=email]", "waiting"),
            ("#login_box input[name=email]", "submitted"),
            // Novelpia greets a successful login with an alert().
            (r#""mode":"inspect""#, "rejected"),
        ] {
            page.expect_login_action()
                .withf(move |e| e.contains(mode))
                .times(1)
                .in_sequence(&mut sequence)
                .returning(move |_| Ok(reply.to_string()));
            if mode.starts_with("#login_box") && reply == "waiting" {
                page.expect_evaluate_json()
                    .times(1)
                    .in_sequence(&mut sequence)
                    .returning(|_| Ok("null".into()));
            }
        }
        page.expect_click_at().never();
        page.expect_get_cookies()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|| {
                Ok(["LOGINKEY", "USERKEY", "AUTOLOGIN"]
                    .into_iter()
                    .map(|name| Cookie {
                        name: name.into(),
                        value: "fixture".into(),
                        domain: ".novelpia.com".into(),
                        path: "/".into(),
                        expires: None,
                        http_only: true,
                        secure: true,
                    })
                    .collect())
            });
        let cookies = attempt_with_bw(&bitwarden, Platform::Novelpia, &page, &cli)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cookies.len(), 3);
    }

    #[tokio::test]
    async fn missing_cli_leaves_login_to_viewer_without_touching_form() {
        let directory = tempfile::tempdir().unwrap();
        let mut page = MockPageDriver::new();
        page.expect_login_action()
            .withf(|expression| expression.contains(r#""mode":"inspect""#))
            .once()
            .returning(|_| Ok("waiting".into()));
        assert!(attempt_with_bw(
            &settings(),
            Platform::Instagram,
            &page,
            &directory.path().join("missing")
        )
        .await
        .unwrap()
        .is_none());
    }

    #[tokio::test]
    async fn authenticated_redirect_reuses_browser_cookies_even_without_cli() {
        let directory = tempfile::tempdir().unwrap();
        let bitwarden = BitwardenConfig {
            items: [("munpia".into(), uuid::Uuid::nil().to_string())].into(),
        };
        let mut page = MockPageDriver::new();
        page.expect_login_action()
            .withf(|expression| expression.contains(r#""mode":"inspect""#))
            .once()
            .returning(|_| Ok("complete".into()));
        page.expect_get_cookies().once().returning(|| {
            Ok(vec![Cookie {
                name: "TOKEN".into(),
                value: "fixture".into(),
                domain: ".munpia.com".into(),
                path: "/".into(),
                expires: None,
                http_only: true,
                secure: true,
            }])
        });

        let cookies = attempt_with_bw(
            &bitwarden,
            Platform::Munpia,
            &page,
            &directory.path().join("missing"),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(cookies.len(), 1);
    }
}
