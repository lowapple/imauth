use crate::config::BitwardenConfig;
use crate::domain::auth::{classify_auth_state, AuthCheckpoint};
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
        _ => return Ok(None),
    };
    let Ok(id) = uuid::Uuid::parse_str(id) else {
        return Ok(None);
    };
    let login_url = platform.login_url();
    let inspect = json!({
        "loginUrl": login_url, "mode": "inspect", "munpia": platform == Platform::Munpia,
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
    let status = action(
        page,
        json!({
            "loginUrl": login_url, "mode": "login", "fields": fields,
            "username": username, "password": password,
        }),
    )
    .await?;
    if status != "submitted" {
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
        if state == "complete" {
            if let AuthCheckpoint::Connected(cookies) =
                classify_auth_state(page.get_cookies().await?, platform)
            {
                return Ok(Some(cookies));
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
        tokio::time::sleep(Duration::from_millis(400)).await;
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
