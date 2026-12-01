use crate::domain::session::Cookie;
use crate::{ImauthError, Result};
use async_trait::async_trait;

/// Limits a page enforces while it fetches for a platform: main-frame
/// navigations outside `hosts` are blocked, and with `capture_files` a
/// main-frame response that is a file (an attachment or a non-HTML body) is
/// read into memory, up to `max_file_bytes`, instead of being shown or saved.
#[derive(Debug, Clone, Copy)]
pub struct FetchGuard {
    pub hosts: &'static [&'static str],
    pub capture_files: bool,
    pub max_file_bytes: usize,
}

/// What a guarded page shows now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageState {
    pub url: String,
    pub title: String,
    /// `document.readyState` is `complete`.
    pub ready: bool,
    /// Status of the last main-frame document response.
    pub http_status: Option<u16>,
    /// A main-frame navigation outside the allowed hosts, without its query.
    pub blocked_url: Option<String>,
    /// The last JavaScript dialog (accepted automatically so it cannot block
    /// the page).
    pub dialog: Option<String>,
    /// A navigation started with `start_navigation` has no final main-frame
    /// response yet, so the document shown is still the previous one.
    pub navigation_pending: bool,
    /// Why the last started navigation failed before any response (for
    /// example a DNS error); a captured file does not count as a failure.
    pub navigation_error: Option<String>,
}

/// A main-frame file response read by a guarded page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFile {
    pub url: String,
    pub http_status: u16,
    pub content_type: String,
    pub content_disposition: Option<String>,
    pub bytes: Vec<u8>,
}

fn unsupported<T>(operation: &str) -> Result<T> {
    Err(ImauthError::Browser(format!(
        "{operation} is not supported by this browser"
    )))
}

/// Acquires an isolated browser session (e.g. a CDP target) from a pool.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait BrowserSessionFactory: Send + Sync {
    async fn acquire(&self) -> Result<Box<dyn BrowserSession>>;
    fn viewer_url(&self) -> Option<String>;
}

/// A live browser instance the use case can drive.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait BrowserSession: Send + Sync {
    async fn new_page(&mut self) -> Result<Box<dyn PageDriver>>;
    async fn reconnect(&mut self) -> Result<Box<dyn PageDriver>>;
    async fn wait_disconnected(&self);
    async fn close(&mut self) -> Result<()>;
    async fn existing_pages(&self) -> Result<Vec<Box<dyn PageDriver>>>;
    fn viewer_url(&self) -> String;
}

/// Page-level interactions needed for user-driven login.
/// Navigate, read cookies, and prepare the provider's login page.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait PageDriver: Send + Sync {
    async fn navigate(&self, url: &str, timeout_secs: u64) -> Result<()>;
    async fn get_cookies(&self) -> Result<Vec<Cookie>>;
    async fn screenshot(&self) -> Result<Vec<u8>>;
    async fn content_html(&self) -> Result<String>;
    /// Evaluates a JavaScript expression in the page (for example to open a
    /// login dialog). The result is discarded.
    async fn run_script(&self, expression: &str) -> Result<()>;
    /// Registers a provider script for each document in this login page.
    async fn add_init_script(&self, _script: &str) -> Result<()> {
        unsupported("add_init_script")
    }
    /// Evaluate a login action and suppress browser error details containing the expression.
    async fn login_action(&self, _expression: &str) -> Result<String> {
        Err(crate::ImauthError::Browser(
            "Login actions are unavailable".into(),
        ))
    }
    async fn close(&self) -> Result<()>;

    /// Starts enforcing `guard` on this page until it closes.
    async fn guard(&self, _guard: FetchGuard) -> Result<()> {
        unsupported("guard")
    }
    /// Starts a main-frame navigation without waiting for the page to load.
    async fn start_navigation(&self, _url: &str, _referrer: Option<String>) -> Result<()> {
        unsupported("start_navigation")
    }
    async fn state(&self) -> Result<PageState> {
        unsupported("state")
    }
    /// Takes the file the guard captured, if any. A file over the size limit
    /// is reported once as an error.
    async fn take_file(&self) -> Result<Option<CapturedFile>> {
        unsupported("take_file")
    }
    /// Evaluates an expression and returns its value as JSON text.
    async fn evaluate_json(&self, _expression: &str) -> Result<String> {
        unsupported("evaluate_json")
    }
    /// Clicks with the left mouse button at viewport CSS coordinates.
    async fn click_at(&self, _x: f64, _y: f64) -> Result<()> {
        unsupported("click_at")
    }
}
