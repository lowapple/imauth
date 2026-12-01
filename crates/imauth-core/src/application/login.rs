mod bitwarden;
mod control;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod tests;

use self::control::{LoginControl, LoginFailure, CLEANUP_TIMEOUT};
use crate::domain::auth::{classify_auth_state, AuthCheckpoint};
use crate::domain::session::{Cookie, Session, SessionState};
use crate::domain::Platform;
use crate::ports::browser::{BrowserSession, BrowserSessionFactory};
use crate::ports::repository::{CookieRepository, SessionRepository};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;

const DEFAULT_PREPARATION_TIMEOUT: Duration = Duration::from_secs(90);
const DEFAULT_PAGE_TIMEOUT: Duration = Duration::from_secs(30);
const COOKIE_POLL_INTERVAL: Duration = Duration::from_secs(2);
const MAX_ERRORS_BEFORE_RECONNECT: u32 = 3;

#[derive(Debug, Clone)]
pub enum LoginEvent {
    Started(Session),
    WaitingForUser(Session, String),
    Final(Session, Vec<Cookie>),
}

pub struct LoginUseCase {
    sessions: Arc<dyn SessionRepository>,
    cookies: Arc<dyn CookieRepository>,
    browser: Arc<dyn BrowserSessionFactory>,
    login_timeout: Duration,
    preparation_timeout: Duration,
    page_timeout: Duration,
    bitwarden: crate::config::BitwardenConfig,
}

impl LoginUseCase {
    pub fn new(
        sessions: Arc<dyn SessionRepository>,
        cookies: Arc<dyn CookieRepository>,
        browser: Arc<dyn BrowserSessionFactory>,
        login_timeout: Duration,
    ) -> Self {
        Self {
            sessions,
            cookies,
            browser,
            login_timeout,
            preparation_timeout: DEFAULT_PREPARATION_TIMEOUT,
            page_timeout: DEFAULT_PAGE_TIMEOUT,
            bitwarden: Default::default(),
        }
    }

    pub fn with_browser_timeouts(mut self, preparation: Duration, page: Duration) -> Self {
        self.preparation_timeout = preparation;
        self.page_timeout = page;
        self
    }

    pub fn with_bitwarden(mut self, config: crate::config::BitwardenConfig) -> Self {
        self.bitwarden = config;
        self
    }

    pub async fn execute(&self, platform: Platform, tx: mpsc::Sender<LoginEvent>) {
        let preparation_deadline = Instant::now() + self.preparation_timeout;
        let initial = Session::new(uuid::Uuid::new_v4().to_string(), platform.as_str().into());
        let created = tokio::select! {
            biased;
            _ = tx.closed() => return,
            result = tokio::time::timeout(CLEANUP_TIMEOUT, self.sessions.create(initial.clone())) => result,
        };
        let mut session = match created {
            Ok(Ok(session)) => session,
            error => {
                tracing::error!(?error, "failed to create login session");
                let mut failed = initial;
                failed.transition(
                    SessionState::Failed,
                    Some("Failed to create session".into()),
                );
                let _ = tokio::time::timeout(
                    CLEANUP_TIMEOUT,
                    tx.send(LoginEvent::Final(failed, vec![])),
                )
                .await;
                return;
            }
        };
        let session_id = session.id.clone();
        let control = LoginControl {
            sessions: self.sessions.as_ref(),
            session_id: &session_id,
            tx: &tx,
            deadline: preparation_deadline,
            stage: "browser preparation",
        };
        let result = async {
            control
                .run(send(&tx, LoginEvent::Started(session.clone())))
                .await?;
            let mut browser = control.run(self.browser.acquire()).await?;
            let result = self
                .login_in_browser(platform, &mut session, browser.as_mut(), &control)
                .await;
            match tokio::time::timeout(CLEANUP_TIMEOUT, browser.close()).await {
                Ok(Ok(())) => {}
                error => tracing::warn!(%session_id, ?error, "failed to close login browser"),
            }
            result
        }
        .await;

        let cookies = match result {
            Ok(cookies) => cookies,
            Err(error) => {
                session.transition(SessionState::Failed, Some(error.to_string()));
                if let Err(error) = tokio::time::timeout(CLEANUP_TIMEOUT, async {
                    self.sessions.update(&session).await
                })
                .await
                .unwrap_or_else(|_| {
                    Err(crate::ImauthError::Database(
                        "Session update timed out".into(),
                    ))
                }) {
                    tracing::warn!(%session_id, %error, "failed to persist terminal login state");
                }
                vec![]
            }
        };
        let _ = tokio::time::timeout(
            CLEANUP_TIMEOUT,
            tx.send(LoginEvent::Final(session, cookies)),
        )
        .await;
    }

    async fn login_in_browser(
        &self,
        platform: Platform,
        session: &mut Session,
        browser: &mut dyn BrowserSession,
        preparation: &LoginControl<'_>,
    ) -> Result<Vec<Cookie>, LoginFailure> {
        let page_control = LoginControl {
            deadline: preparation.deadline.min(Instant::now() + self.page_timeout),
            stage: "page creation",
            ..*preparation
        };
        let mut page = page_control.run(browser.new_page()).await?;
        session.transition(
            SessionState::Loading,
            Some(format!("Opening {} login page...", platform.as_str())),
        );
        preparation.run(self.sessions.update(session)).await?;
        if platform == Platform::Cineaste {
            match preparation
                .run(page.add_init_script(include_str!("login/cineaste.js")))
                .await
            {
                Ok(()) => {}
                Err(LoginFailure::Operation(error)) => {
                    tracing::warn!(%error, "Cineaste login setup script failed");
                }
                Err(failure) => return Err(failure),
            }
        }
        let automatic_enabled = self.bitwarden.items.contains_key(platform.as_str());
        if automatic_enabled {
            // Without it a rejected automatic login can leave an alert()
            // blocking the page handed to the viewer.
            match preparation
                .run(page.add_init_script(include_str!("login/submission.js")))
                .await
            {
                Ok(()) => {}
                Err(LoginFailure::Operation(error)) => {
                    tracing::warn!(%error, "automatic login setup script failed");
                }
                Err(failure) => return Err(failure),
            }
        }
        preparation
            .run(page.navigate(platform.login_url(), self.page_timeout.as_secs()))
            .await?;
        if let Some(script) = platform.login_page_script() {
            // Best effort: a missing dialog only costs the user a tap, so only
            // cancellation and the preparation deadline stop the login here.
            match preparation.run(page.run_script(script)).await {
                Ok(()) => {}
                Err(LoginFailure::Operation(error)) => {
                    tracing::warn!(platform = platform.as_str(), %error, "login page script failed");
                }
                Err(failure) => return Err(failure),
            }
        }
        let mut automatic_cookies = if automatic_enabled {
            let automatic = LoginControl {
                deadline: Instant::now() + bitwarden::AUTOMATIC_TIMEOUT,
                stage: "automatic login",
                ..*preparation
            };
            match automatic
                .run(bitwarden::attempt(&self.bitwarden, platform, page.as_ref()))
                .await
            {
                Ok(cookies) => cookies,
                Err(LoginFailure::Operation(_) | LoginFailure::TimedOut(_)) => None,
                Err(failure) => return Err(failure),
            }
        } else {
            None
        };
        if automatic_cookies.is_none() {
            session.transition(
                SessionState::WaitingForUser,
                Some("Waiting for user to log in via browser".into()),
            );
            let handoff = if automatic_enabled {
                LoginControl {
                    deadline: Instant::now() + CLEANUP_TIMEOUT,
                    stage: "viewer handoff",
                    ..*preparation
                }
            } else {
                LoginControl { ..*preparation }
            };
            handoff.run(self.sessions.update(session)).await?;
            handoff
                .run(send(
                    preparation.tx,
                    LoginEvent::WaitingForUser(session.clone(), browser.viewer_url()),
                ))
                .await?;
        }

        let control = LoginControl {
            deadline: Instant::now() + self.login_timeout,
            stage: "user login",
            ..*preparation
        };
        let mut errors = 0;
        loop {
            if control.run(self.sessions.get(&session.id)).await?.is_none() {
                return Err(LoginFailure::Cancelled);
            }
            // bitwarden.rs confirms the signed-in page before it returns cookies.
            let automatic = automatic_cookies.is_some();
            let result = if let Some(cookies) = automatic_cookies.take() {
                Ok(cookies)
            } else {
                control.run(async {
                    tokio::select! {
                        biased;
                        cookies = page.get_cookies() => cookies,
                        _ = browser.wait_disconnected() => Err(crate::ImauthError::Browser("CDP disconnected".into())),
                    }
                }).await
            };
            match result {
                Ok(raw) => {
                    errors = 0;
                    let checkpoint = match classify_auth_state(raw, platform) {
                        AuthCheckpoint::Connected(_)
                            if !automatic && !member_page(platform, page.as_ref()).await =>
                        {
                            AuthCheckpoint::Pending
                        }
                        checkpoint => checkpoint,
                    };
                    if let AuthCheckpoint::Connected(cookies) = checkpoint {
                        session
                            .transition(SessionState::Connected, Some("Login successful".into()));
                        // Persist outside the user-login deadline: cancelling an
                        // in-flight SQLite commit can store cookies under a
                        // session the error path then marks failed.
                        match tokio::time::timeout(
                            CLEANUP_TIMEOUT,
                            self.cookies.save_login(session, &cookies),
                        )
                        .await
                        {
                            Ok(result) => result.map_err(LoginFailure::from)?,
                            Err(_) => {
                                // The timed-out commit may still land
                                // afterwards; re-check briefly before
                                // declaring failure, or the Failed update can
                                // race a commit that succeeded.
                                let mut persisted = false;
                                for _ in 0..5 {
                                    match tokio::time::timeout(
                                        CLEANUP_TIMEOUT,
                                        self.sessions.get(&session.id),
                                    )
                                    .await
                                    {
                                        Ok(Ok(Some(stored)))
                                            if stored.state == SessionState::Connected =>
                                        {
                                            persisted = true;
                                            break;
                                        }
                                        Ok(Ok(Some(_))) => {
                                            tokio::time::sleep(std::time::Duration::from_millis(
                                                200,
                                            ))
                                            .await;
                                        }
                                        _ => break,
                                    }
                                }
                                if !persisted {
                                    return Err(LoginFailure::Operation(
                                        crate::ImauthError::Database(
                                            "login persistence timed out".into(),
                                        ),
                                    ));
                                }
                            }
                        }
                        return Ok(cookies);
                    }
                }
                Err(LoginFailure::Operation(error)) => {
                    errors += 1;
                    tracing::warn!(session_id = %session.id, %error, errors, "cookie poll failed");
                    if errors >= MAX_ERRORS_BEFORE_RECONNECT {
                        page = control.run(browser.reconnect()).await?;
                        errors = 0;
                        continue;
                    }
                }
                Err(error) => return Err(error),
            }
            let disconnected = control
                .run(async {
                    tokio::select! {
                        _ = browser.wait_disconnected() => Ok(true),
                        _ = tokio::time::sleep(COOKIE_POLL_INTERVAL) => Ok(false),
                    }
                })
                .await?;
            if disconnected {
                page = control.run(browser.reconnect()).await?;
                errors = 0;
            }
        }
    }
}

async fn send(tx: &mpsc::Sender<LoginEvent>, event: LoginEvent) -> crate::Result<()> {
    tx.send(event)
        .await
        .map_err(|_| crate::ImauthError::Browser("Login cancelled".into()))
}

/// Whether the login page shows a signed-in member, for providers whose
/// cookies alone can be stale ([`Platform::login_member_script`]). An
/// evaluation error (a navigation in progress) counts as "not yet".
async fn member_page(platform: Platform, page: &dyn crate::ports::browser::PageDriver) -> bool {
    match platform.login_member_script() {
        None => true,
        Some(script) => page
            .evaluate_json(script)
            .await
            .is_ok_and(|json| json.trim() == "true"),
    }
}
