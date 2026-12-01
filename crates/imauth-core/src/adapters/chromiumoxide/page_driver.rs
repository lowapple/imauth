use crate::adapters::chromiumoxide::fetch_guard::{self, GuardTask};
use crate::domain::session::Cookie;
use crate::ports::browser::{CapturedFile, FetchGuard, PageDriver, PageState};
use crate::ImauthError;
use crate::Result;
use async_trait::async_trait;
use chromiumoxide::page::Page;
use std::future::Future;
use std::time::Duration;
use tokio::sync::watch;

const COOKIE_READ_TIMEOUT: Duration = Duration::from_secs(10);
const PAGE_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(5);
const NAVIGATION_START_TIMEOUT: Duration = Duration::from_secs(15);
const CLICK_STEP_DELAY: Duration = Duration::from_millis(80);

pub struct ChromiumOxidePageDriver {
    page: tokio::sync::Mutex<Option<Page>>,
    disconnected: watch::Receiver<bool>,
    guard: std::sync::Mutex<Option<GuardTask>>,
}

async fn run_while_connected<T>(
    mut disconnected: watch::Receiver<bool>,
    operation: impl Future<Output = Result<T>>,
) -> Result<T> {
    if *disconnected.borrow() {
        return Err(ImauthError::Browser("CDP handler disconnected".into()));
    }
    tokio::select! {
        biased;
        _ = disconnected.changed() => {
            Err(ImauthError::Browser("CDP handler disconnected".into()))
        }
        result = operation => result,
    }
}

impl ChromiumOxidePageDriver {
    pub fn new(page: Page, disconnected: watch::Receiver<bool>) -> Self {
        Self {
            page: tokio::sync::Mutex::new(Some(page)),
            disconnected,
            guard: std::sync::Mutex::new(None),
        }
    }

    async fn live_page(&self, operation: &str) -> Result<Page> {
        self.page
            .lock()
            .await
            .as_ref()
            .cloned()
            .ok_or_else(|| ImauthError::Browser(format!("{operation}: page already closed")))
    }

    fn guard_shared(&self) -> Result<std::sync::Arc<std::sync::Mutex<fetch_guard::GuardShared>>> {
        self.guard
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|task| task.shared.clone())
            .ok_or_else(|| ImauthError::Browser("page has no fetch guard".into()))
    }
}

/// Wraps an expression so its value comes back as JSON text (`null` for
/// `undefined`).
fn json_expression(expression: &str) -> String {
    format!("(() => {{ const value = ({expression}); return JSON.stringify(value === undefined ? null : value); }})()")
}

#[derive(serde::Deserialize)]
struct DocumentState {
    url: String,
    title: String,
    ready: bool,
}

#[async_trait]
impl PageDriver for ChromiumOxidePageDriver {
    async fn navigate(&self, url: &str, timeout_secs: u64) -> Result<()> {
        tokio::time::timeout(
            Duration::from_secs(timeout_secs),
            run_while_connected(self.disconnected.clone(), async {
                let guard = self.page.lock().await;
                let page = guard
                    .as_ref()
                    .ok_or_else(|| ImauthError::Browser("navigate: page already closed".into()))?;
                page.goto(url)
                    .await
                    .map_err(|e| ImauthError::Browser(format!("Navigation failed: {e}")))?;
                page.wait_for_navigation().await.map_err(|e| {
                    ImauthError::Browser(format!("Wait for navigation failed: {e}"))
                })?;
                Ok(())
            }),
        )
        .await
        .map_err(|_| {
            ImauthError::Browser(format!(
                "Navigation to {url} timed out after {timeout_secs}s"
            ))
        })??;
        Ok(())
    }

    async fn get_cookies(&self) -> Result<Vec<Cookie>> {
        let cookies = tokio::time::timeout(
            COOKIE_READ_TIMEOUT,
            run_while_connected(self.disconnected.clone(), async {
                let guard = self.page.lock().await;
                let page = guard.as_ref().ok_or_else(|| {
                    ImauthError::Browser("get_cookies: page already closed".into())
                })?;
                page.get_cookies()
                    .await
                    .map_err(|e| ImauthError::Browser(format!("Failed to get cookies: {e}")))
            }),
        )
        .await
        .map_err(|_| {
            ImauthError::Browser(format!(
                "Cookie read timed out after {}s",
                COOKIE_READ_TIMEOUT.as_secs()
            ))
        })??;

        Ok(cookies
            .into_iter()
            .map(|c| Cookie {
                name: c.name,
                value: c.value,
                domain: c.domain,
                path: c.path,
                expires: if c.expires > 0.0 {
                    chrono::DateTime::from_timestamp(c.expires as i64, 0)
                } else {
                    None
                },
                http_only: c.http_only,
                secure: c.secure,
            })
            .collect())
    }

    async fn screenshot(&self) -> Result<Vec<u8>> {
        run_while_connected(self.disconnected.clone(), async {
            let guard = self.page.lock().await;
            let page = guard
                .as_ref()
                .ok_or_else(|| ImauthError::Browser("screenshot: page already closed".into()))?;
            let params = chromiumoxide::page::ScreenshotParams::builder().build();
            page.screenshot(params)
                .await
                .map_err(|e| ImauthError::Browser(format!("Screenshot failed: {e}")))
        })
        .await
    }

    async fn run_script(&self, expression: &str) -> Result<()> {
        tokio::time::timeout(
            SCRIPT_TIMEOUT,
            run_while_connected(self.disconnected.clone(), async {
                let guard = self.page.lock().await;
                let page = guard.as_ref().ok_or_else(|| {
                    ImauthError::Browser("run_script: page already closed".into())
                })?;
                page.evaluate(expression)
                    .await
                    .map_err(|e| ImauthError::Browser(format!("run_script failed: {e}")))?;
                Ok(())
            }),
        )
        .await
        .map_err(|_| ImauthError::Browser("run_script timed out".into()))?
    }

    async fn add_init_script(&self, script: &str) -> Result<()> {
        tokio::time::timeout(
            SCRIPT_TIMEOUT,
            run_while_connected(self.disconnected.clone(), async {
                self.live_page("add_init_script")
                    .await?
                    .add_init_script(script)
                    .await
                    .map_err(|_| {
                        ImauthError::Browser("Login setup script registration failed".into())
                    })?;
                Ok(())
            }),
        )
        .await
        .map_err(|_| ImauthError::Browser("Login setup script registration timed out".into()))?
    }

    async fn login_action(&self, expression: &str) -> Result<String> {
        let failed = || ImauthError::Browser("Browser login action failed".into());
        tokio::time::timeout(
            SCRIPT_TIMEOUT,
            run_while_connected(self.disconnected.clone(), async {
                let guard = self.page.lock().await;
                let page = guard.as_ref().ok_or_else(failed)?;
                page.evaluate_expression(expression)
                    .await
                    .map_err(|_| failed())?
                    .into_value()
                    .map_err(|_| failed())
            }),
        )
        .await
        .map_err(|_| failed())?
    }

    async fn content_html(&self) -> Result<String> {
        run_while_connected(self.disconnected.clone(), async {
            let guard = self.page.lock().await;
            let page = guard
                .as_ref()
                .ok_or_else(|| ImauthError::Browser("content_html: page already closed".into()))?;
            page.evaluate("() => document.documentElement.outerHTML")
                .await
                .map_err(|e| ImauthError::Browser(format!("content_html eval failed: {e}")))?
                .into_value()
                .map_err(|e| ImauthError::Browser(format!("content_html result parse failed: {e}")))
        })
        .await
    }

    async fn guard(&self, guard: FetchGuard) -> Result<()> {
        let page = self.live_page("guard").await?;
        let task = tokio::time::timeout(
            SCRIPT_TIMEOUT,
            run_while_connected(
                self.disconnected.clone(),
                fetch_guard::install(&page, guard),
            ),
        )
        .await
        .map_err(|_| ImauthError::Browser("fetch guard setup timed out".into()))??;
        *self
            .guard
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(task);
        Ok(())
    }

    async fn start_navigation(&self, url: &str, referrer: Option<String>) -> Result<()> {
        use chromiumoxide::cdp::browser_protocol::page::NavigateParams;
        let page = self.live_page("start_navigation").await?;
        let shared = self.guard_shared().ok();
        if let Some(shared) = &shared {
            let mut shared = fetch_guard::lock(shared);
            shared.http_status = None;
            shared.navigation_pending = true;
            shared.navigation_error = None;
            // Whatever the previous navigation captured, blocked, or asked
            // belongs to it; this one starts from a clean slate (a file the
            // previous load left must not answer this one).
            shared.file = None;
            shared.blocked_url = None;
            shared.dialog = None;
        }
        let mut params = NavigateParams::new(url);
        params.referrer = referrer;
        // Page.navigate answers once the navigation commits or fails; a file
        // the guard captured fails it on purpose, so its error is not fatal.
        let response = tokio::time::timeout(
            NAVIGATION_START_TIMEOUT,
            run_while_connected(self.disconnected.clone(), async {
                page.execute(params)
                    .await
                    .map_err(|e| ImauthError::Browser(format!("Navigation failed: {e}")))
            }),
        )
        .await;
        match response {
            Ok(Ok(response)) => {
                if let Some(error) = response.result.error_text.as_deref() {
                    tracing::debug!(%error, "navigation did not commit");
                    // The guard aborts a captured file on purpose; any other
                    // error means the navigation produced nothing.
                    if let Some(shared) = &shared {
                        let mut shared = fetch_guard::lock(shared);
                        if shared.file.is_none() && shared.blocked_url.is_none() {
                            shared.navigation_pending = false;
                            shared.navigation_error = Some(error.to_string());
                        }
                    }
                }
                Ok(())
            }
            Ok(Err(error)) => {
                if let Some(shared) = &shared {
                    fetch_guard::lock(shared).navigation_pending = false;
                }
                Err(error)
            }
            // A slow server leaves the navigation pending; state() follows it.
            Err(_) => Ok(()),
        }
    }

    async fn state(&self) -> Result<PageState> {
        let json = self
            .evaluate_json(
                "({ url: location.href, title: document.title, ready: document.readyState === 'complete' })",
            )
            .await?;
        let document: DocumentState = serde_json::from_str(&json)
            .map_err(|e| ImauthError::Browser(format!("page state parse failed: {e}")))?;
        let shared = self.guard_shared()?;
        let shared = fetch_guard::lock(&shared);
        Ok(PageState {
            url: document.url,
            title: document.title,
            ready: document.ready,
            http_status: shared.http_status,
            blocked_url: shared.blocked_url.clone(),
            dialog: shared.dialog.clone(),
            navigation_pending: shared.navigation_pending,
            navigation_error: shared.navigation_error.clone(),
        })
    }

    async fn take_file(&self) -> Result<Option<CapturedFile>> {
        let shared = self.guard_shared()?;
        let file = fetch_guard::lock(&shared).file.take();
        file.transpose()
    }

    async fn evaluate_json(&self, expression: &str) -> Result<String> {
        let page = self.live_page("evaluate_json").await?;
        let expression = json_expression(expression);
        tokio::time::timeout(
            SCRIPT_TIMEOUT,
            run_while_connected(self.disconnected.clone(), async {
                page.evaluate(expression.as_str())
                    .await
                    .map_err(|e| ImauthError::Browser(format!("evaluate failed: {e}")))?
                    .into_value::<String>()
                    .map_err(|e| ImauthError::Browser(format!("evaluate result parse failed: {e}")))
            }),
        )
        .await
        .map_err(|_| ImauthError::Browser("evaluate timed out".into()))?
    }

    async fn click_at(&self, x: f64, y: f64) -> Result<()> {
        use chromiumoxide::cdp::browser_protocol::input::{
            DispatchMouseEventParams, DispatchMouseEventType, MouseButton,
        };
        let page = self.live_page("click_at").await?;
        let event = |kind: DispatchMouseEventType| {
            let moved = kind == DispatchMouseEventType::MouseMoved;
            let mut params = DispatchMouseEventParams::new(kind, x, y);
            if !moved {
                params.button = Some(MouseButton::Left);
                params.click_count = Some(1);
            }
            params
        };
        run_while_connected(self.disconnected.clone(), async {
            for kind in [
                DispatchMouseEventType::MouseMoved,
                DispatchMouseEventType::MousePressed,
                DispatchMouseEventType::MouseReleased,
            ] {
                page.execute(event(kind))
                    .await
                    .map_err(|e| ImauthError::Browser(format!("click failed: {e}")))?;
                tokio::time::sleep(CLICK_STEP_DELAY).await;
            }
            Ok(())
        })
        .await
    }

    async fn close(&self) -> Result<()> {
        self.guard
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        tokio::time::timeout(PAGE_CLOSE_TIMEOUT, async {
            let mut guard = self.page.lock().await;
            if let Some(page) = guard.take() {
                page.close()
                    .await
                    .map_err(|e| ImauthError::Browser(format!("Failed to close page: {e}")))?;
            }
            Ok(())
        })
        .await
        .map_err(|_| ImauthError::Browser("Page close timed out".into()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pending_page_operation_fails_when_handler_disconnects() {
        // Given a page operation waiting on a live handler.
        let (sender, receiver) = watch::channel(false);
        let operation = run_while_connected(receiver, std::future::pending::<Result<()>>());

        // When the handler reports disconnection.
        sender.send(true).unwrap();
        let result = operation.await;

        // Then the operation fails immediately with the connection cause.
        assert!(matches!(
            result,
            Err(ImauthError::Browser(message)) if message == "CDP handler disconnected"
        ));
    }
}
