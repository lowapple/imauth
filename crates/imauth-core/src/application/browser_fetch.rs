//! Opens pages and downloads attachments inside the signed-in imauth browser.
//!
//! Sites behind a bot check reject plain HTTP clients even with the session
//! cookies, so the request runs in the browser that holds the session. The
//! browser slot is the one logins use; a fetch therefore waits for a running
//! login and the other way round. Fetches run one at a time with a pause
//! between them, and only open the hosts their platform allows.

use crate::domain::browser_fetch::{
    file_name, parse_challenge, ChallengeKind, CHALLENGE_SCRIPT, SUBMIT_CHALLENGE_SCRIPT,
};
use crate::domain::session::Cookie;
use crate::domain::{Platform, ProbeAnswer};
use crate::ports::browser::{
    BrowserSession, BrowserSessionFactory, CapturedFile, FetchGuard, PageDriver,
};
use crate::ports::provider::ProviderClient;
use crate::{ImauthError, Result};
use async_trait::async_trait;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

#[derive(Debug, Clone, Copy)]
pub struct FetchLimits {
    pub max_page_bytes: usize,
    pub max_file_bytes: usize,
    /// Budget for one load without a person involved (loading, automatic
    /// bot-check clicks, the download).
    pub operation_timeout: Duration,
    /// How long a fetch waits for the user to pass a bot check in the viewer.
    pub challenge_timeout: Duration,
    /// Pause after a page fetch before the next fetch starts.
    pub page_interval: Duration,
    /// Pause after an attachment fetch before the next fetch starts.
    pub file_interval: Duration,
    /// Automatic checkbox clicks per bot check before asking the user.
    pub auto_clicks: u32,
    /// Fetches that may wait behind the running one.
    pub max_waiting: usize,
}

impl Default for FetchLimits {
    fn default() -> Self {
        Self {
            max_page_bytes: 8 * 1024 * 1024,
            max_file_bytes: 20 * 1024 * 1024,
            operation_timeout: Duration::from_secs(90),
            challenge_timeout: Duration::from_secs(300),
            page_interval: Duration::from_secs(3),
            file_interval: Duration::from_secs(15),
            auto_clicks: 2,
            max_waiting: 4,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FetchedPage {
    pub final_url: String,
    pub http_status: u16,
    pub title: String,
    pub html: String,
    /// The platform's cookies in the browser after the load.
    pub cookies: Vec<Cookie>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedFile {
    pub final_url: String,
    pub http_status: u16,
    pub content_type: String,
    pub file_name: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchEvent {
    /// The fetch has the browser and started loading.
    Loading,
    /// Automatic clicks did not pass a bot check; the user can pass it in the
    /// viewer and the fetch continues.
    ChallengeRequired { viewer_url: String },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Page,
    File,
}

const POLL_INTERVAL: Duration = Duration::from_millis(500);
/// How long one automatic click gets to pass the check.
const CLICK_SETTLE: Duration = Duration::from_secs(8);
/// How long a submitted bot-check form gets to answer with the file.
const SUBMIT_SETTLE: Duration = Duration::from_secs(15);

/// One fetch's hold on the fetch queue. Dropping it, also when the fetch is
/// cancelled, records when it ended so the next fetch waits `pause` after it.
struct Turn<'a> {
    last: tokio::sync::MutexGuard<'a, Option<(Instant, Duration)>>,
    pause: Duration,
    _waiting: OwnedSemaphorePermit,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.last = Some((Instant::now(), self.pause));
    }
}

/// Where a fetch reports progress, and whether a person can be asked.
struct Progress<'a> {
    events: Option<&'a mpsc::Sender<FetchEvent>>,
    viewer_url: String,
}

pub struct BrowserFetchUseCase {
    browser: Arc<dyn BrowserSessionFactory>,
    limits: FetchLimits,
    /// Serializes fetches; holds when the last one finished and the pause it
    /// asked for.
    last: Mutex<Option<(Instant, Duration)>>,
    waiting: Arc<Semaphore>,
}

impl BrowserFetchUseCase {
    pub fn new(browser: Arc<dyn BrowserSessionFactory>, limits: FetchLimits) -> Self {
        Self {
            browser,
            waiting: Arc::new(Semaphore::new(limits.max_waiting.saturating_add(1))),
            limits,
            last: Mutex::new(None),
        }
    }

    /// Checks `url` against the platform before any browser work.
    pub fn check_url(platform: Platform, url: &str) -> Result<url::Url> {
        if platform.browser_fetch_hosts().is_empty() {
            return Err(ImauthError::Platform(format!(
                "{} has no browser fetch",
                platform.as_str()
            )));
        }
        let parsed = url::Url::parse(url)
            .map_err(|error| ImauthError::NotAllowed(format!("invalid URL: {error}")))?;
        if !platform.allows_browser_fetch(&parsed) {
            return Err(ImauthError::NotAllowed(format!(
                "{} may open only https://{}",
                platform.as_str(),
                platform.browser_fetch_hosts().join(", https://")
            )));
        }
        Ok(parsed)
    }

    pub async fn fetch_page(
        &self,
        platform: Platform,
        url: &str,
        events: &mpsc::Sender<FetchEvent>,
    ) -> Result<FetchedPage> {
        self.fetch_page_with(platform, url, Some(events)).await
    }

    /// Opens `url` without a person to ask; a bot check that automatic clicks
    /// do not pass fails the fetch.
    pub async fn fetch_page_unattended(
        &self,
        platform: Platform,
        url: &str,
    ) -> Result<FetchedPage> {
        self.fetch_page_with(platform, url, None).await
    }

    async fn fetch_page_with(
        &self,
        platform: Platform,
        url: &str,
        events: Option<&mpsc::Sender<FetchEvent>>,
    ) -> Result<FetchedPage> {
        Self::check_url(platform, url)?;
        let _turn = self.take_turn(self.limits.page_interval).await?;
        let result = async {
            let mut session = self.browser.acquire().await?;
            let mut progress = Progress {
                events,
                viewer_url: session.viewer_url(),
            };
            let result = async {
                let page = self
                    .open_guarded(session.as_mut(), platform, Want::Page)
                    .await?;
                let result = async {
                    progress.loading().await?;
                    self.load(page.as_ref(), url, None, Want::Page, &mut progress)
                        .await?;
                    self.read_page(page.as_ref(), platform).await
                }
                .await;
                let _ = page.close().await;
                result
            }
            .await;
            close_session(session.as_mut()).await;
            result
        }
        .await;
        result
    }

    pub async fn fetch_attachment(
        &self,
        platform: Platform,
        url: &str,
        referer_url: Option<&str>,
        events: &mpsc::Sender<FetchEvent>,
    ) -> Result<FetchedFile> {
        Self::check_url(platform, url)?;
        if let Some(referer) = referer_url {
            Self::check_url(platform, referer)?;
        }
        let _turn = self.take_turn(self.limits.file_interval).await?;
        let result = async {
            let mut session = self.browser.acquire().await?;
            let mut progress = Progress {
                events: Some(events),
                viewer_url: session.viewer_url(),
            };
            let result = async {
                let page = self
                    .open_guarded(session.as_mut(), platform, Want::File)
                    .await?;
                let result = async {
                    progress.loading().await?;
                    if let Some(referer) = referer_url {
                        self.load(page.as_ref(), referer, None, Want::Page, &mut progress)
                            .await?;
                    }
                    let file = self
                        .load(page.as_ref(), url, referer_url, Want::File, &mut progress)
                        .await?
                        .ok_or_else(|| {
                            ImauthError::FetchFailed("the download ended without a file".into())
                        })?;
                    Ok(FetchedFile {
                        file_name: file_name(file.content_disposition.as_deref(), &file.url),
                        final_url: file.url,
                        http_status: file.http_status,
                        content_type: file.content_type,
                        bytes: file.bytes,
                    })
                }
                .await;
                let _ = page.close().await;
                result
            }
            .await;
            close_session(session.as_mut()).await;
            result
        }
        .await;
        result
    }

    async fn take_turn(&self, pause: Duration) -> Result<Turn<'_>> {
        let waiting = self.waiting.clone().try_acquire_owned().map_err(|_| {
            ImauthError::Busy("too many browser fetches are waiting; retry later".into())
        })?;
        let last = self.last.lock().await;
        if let Some((finished, pause)) = *last {
            tokio::time::sleep_until(finished + pause).await;
        }
        Ok(Turn {
            last,
            pause,
            _waiting: waiting,
        })
    }

    async fn open_guarded(
        &self,
        session: &mut dyn BrowserSession,
        platform: Platform,
        want: Want,
    ) -> Result<Box<dyn PageDriver>> {
        let page = session.new_page().await?;
        let guarded = page
            .guard(FetchGuard {
                hosts: platform.browser_fetch_hosts(),
                capture_files: want == Want::File,
                max_file_bytes: self.limits.max_file_bytes,
            })
            .await;
        if let Err(error) = guarded {
            let _ = page.close().await;
            return Err(error);
        }
        Ok(page)
    }

    /// Navigates to `url` and drives the page until it shows the wanted
    /// result, passing bot checks on the way. Returns the captured file when
    /// `want` is a file.
    async fn load(
        &self,
        page: &dyn PageDriver,
        url: &str,
        referrer: Option<&str>,
        want: Want,
        progress: &mut Progress<'_>,
    ) -> Result<Option<CapturedFile>> {
        page.start_navigation(url, referrer.map(str::to_string))
            .await?;
        let mut deadline = Instant::now() + self.limits.operation_timeout;
        let mut clicks: Option<(ChallengeKind, u32)> = None;
        let mut last_click: Option<Instant> = None;
        let mut submitted: Option<Instant> = None;
        let mut asked_user = false;
        loop {
            if Instant::now() >= deadline {
                return Err(ImauthError::Timeout(if asked_user {
                    "the bot check was not passed in the viewer in time".into()
                } else {
                    format!("{} did not finish loading", without_query(url))
                }));
            }
            if let Some(file) = page.take_file().await? {
                // A navigation the guard read as a file never shows a
                // document, so a page load that ends with one (a referer that
                // is itself a download link) would otherwise wait out its
                // whole budget. Only a file load may return it.
                return match want {
                    Want::File => Ok(Some(file)),
                    Want::Page => Err(ImauthError::FetchFailed(format!(
                        "{} answered with a file, not a page",
                        without_query(url)
                    ))),
                };
            }
            let state = match page.state().await {
                Ok(state) => state,
                // A document being replaced cannot be evaluated; try again.
                Err(_) => {
                    tokio::time::sleep(POLL_INTERVAL).await;
                    continue;
                }
            };
            if let Some(blocked) = state.blocked_url {
                return Err(ImauthError::NotAllowed(format!(
                    "the page tried to open {blocked}"
                )));
            }
            if let Some(error) = state.navigation_error {
                return Err(ImauthError::FetchFailed(format!(
                    "{} could not be opened: {error}",
                    without_query(url)
                )));
            }
            // Until the navigation's own response arrives, the document is
            // still the previous one (a slow download keeps the referer page).
            if state.navigation_pending || !state.ready || state.url == "about:blank" {
                tokio::time::sleep(POLL_INTERVAL).await;
                continue;
            }
            // Only a successful check may conclude there is no bot check.
            let checked = page
                .evaluate_json(CHALLENGE_SCRIPT)
                .await
                .ok()
                .and_then(|json| parse_challenge(&json).ok());
            let Some(challenge) = checked else {
                tokio::time::sleep(POLL_INTERVAL).await;
                continue;
            };
            let Some(challenge) = challenge else {
                if want == Want::Page {
                    return Ok(None);
                }
                if submitted.is_some_and(|at| at.elapsed() < SUBMIT_SETTLE) {
                    tokio::time::sleep(POLL_INTERVAL).await;
                    continue;
                }
                // The file may have landed while the page was being read.
                if let Some(file) = page.take_file().await? {
                    return Ok(Some(file));
                }
                let said = state.dialog.unwrap_or(state.title);
                return Err(ImauthError::FetchFailed(format!(
                    "{} answered with a page, not a file: {said}",
                    without_query(url)
                )));
            };

            if challenge.solved {
                // A solved reCAPTCHA whose form has not been sent (the user
                // may stop after the checkbox in the viewer).
                if challenge.kind == ChallengeKind::Recaptcha && submitted.is_none() {
                    page.evaluate_json(SUBMIT_CHALLENGE_SCRIPT).await?;
                    submitted = Some(Instant::now());
                } else if submitted.is_some_and(|at| at.elapsed() >= SUBMIT_SETTLE) {
                    submitted = None;
                }
                tokio::time::sleep(POLL_INTERVAL).await;
                continue;
            }
            if last_click.is_some_and(|at| at.elapsed() < CLICK_SETTLE) {
                tokio::time::sleep(POLL_INTERVAL).await;
                continue;
            }
            let used = match clicks {
                Some((kind, count)) if kind == challenge.kind => count,
                _ => 0,
            };
            if !asked_user && !challenge.puzzle && used < self.limits.auto_clicks {
                tracing::info!(kind = ?challenge.kind, attempt = used + 1, "clicking bot check");
                page.click_at(challenge.x, challenge.y).await?;
                clicks = Some((challenge.kind, used + 1));
                last_click = Some(Instant::now());
                continue;
            }
            if !asked_user {
                let Some(events) = progress.events else {
                    return Err(ImauthError::FetchFailed(format!(
                        "{:?} bot check needs a person in the viewer",
                        challenge.kind
                    )));
                };
                tracing::info!(kind = ?challenge.kind, puzzle = challenge.puzzle, "bot check needs the user");
                send(
                    events,
                    FetchEvent::ChallengeRequired {
                        viewer_url: progress.viewer_url.clone(),
                    },
                )
                .await?;
                asked_user = true;
                deadline = Instant::now() + self.limits.challenge_timeout;
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    async fn read_page(&self, page: &dyn PageDriver, platform: Platform) -> Result<FetchedPage> {
        let state = page.state().await?;
        let final_url = url::Url::parse(&state.url)
            .map_err(|error| ImauthError::Browser(format!("bad page URL: {error}")))?;
        if !platform.allows_browser_fetch(&final_url) {
            return Err(ImauthError::NotAllowed(format!(
                "the page ended at {}",
                without_query(&state.url)
            )));
        }
        let html = page.content_html().await?;
        if html.len() > self.limits.max_page_bytes {
            return Err(ImauthError::TooLarge(format!(
                "the page is larger than {} bytes",
                self.limits.max_page_bytes
            )));
        }
        let cookies = platform.filter_cookies(page.get_cookies().await.unwrap_or_default());
        Ok(FetchedPage {
            final_url: state.url,
            http_status: state.http_status.unwrap_or(0),
            title: state.title,
            html,
            cookies,
        })
    }
}

impl Progress<'_> {
    async fn loading(&self) -> Result<()> {
        match self.events {
            Some(events) => send(events, FetchEvent::Loading).await,
            None => Ok(()),
        }
    }
}

async fn close_session(session: &mut dyn BrowserSession) {
    if let Err(error) = session.close().await {
        tracing::warn!(%error, "failed to close fetch browser session");
    }
}

async fn send(events: &mpsc::Sender<FetchEvent>, event: FetchEvent) -> Result<()> {
    events
        .send(event)
        .await
        .map_err(|_| ImauthError::FetchFailed("the caller went away".into()))
}

fn without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or("")
}

/// [`ProviderClient`] that opens the probe page in the imauth browser, for
/// platforms whose pages a plain request cannot reach. The browser's own
/// cookies are used. Its cookies are returned for saving only when its
/// account cookie matches the stored session's; a different account makes the
/// check inconclusive, so one account's cookies never replace another's.
pub struct BrowserProbeClient {
    fetch: Arc<BrowserFetchUseCase>,
}

impl BrowserProbeClient {
    pub fn new(fetch: Arc<BrowserFetchUseCase>) -> Self {
        Self { fetch }
    }
}

#[async_trait]
impl ProviderClient for BrowserProbeClient {
    async fn get(&self, url: &str, cookies: &[Cookie]) -> Result<ProbeAnswer> {
        let parsed =
            url::Url::parse(url).map_err(|error| ImauthError::Provider(error.to_string()))?;
        let platform = Platform::for_browser_fetch(&parsed).ok_or_else(|| {
            ImauthError::Provider(format!("no browser probe for {}", without_query(url)))
        })?;
        let page = self
            .fetch
            .fetch_page_unattended(platform, url)
            .await
            .map_err(|error| ImauthError::Provider(error.to_string()))?;
        let set_cookies = match same_account(platform, cookies, &page.cookies) {
            Some(true) => page.cookies,
            Some(false) => {
                return Err(ImauthError::Provider(
                    "the browser is signed in to a different account".into(),
                ))
            }
            None => Vec::new(),
        };
        Ok(ProbeAnswer {
            status: page.http_status,
            location: None,
            body: page.html,
            set_cookies,
        })
    }
}

/// Whether the browser holds the stored session's account; `None` when either
/// side does not name an account.
fn same_account(platform: Platform, stored: &[Cookie], browser: &[Cookie]) -> Option<bool> {
    let name = platform.account_cookie_name()?;
    let value = |cookies: &[Cookie]| {
        cookies
            .iter()
            .find(|cookie| cookie.name == name && !cookie.value.is_empty())
            .map(|cookie| cookie.value.clone())
    };
    Some(value(stored)? == value(browser)?)
}

#[cfg(test)]
#[path = "browser_fetch_tests.rs"]
mod tests;
