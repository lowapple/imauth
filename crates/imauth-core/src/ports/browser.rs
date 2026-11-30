use crate::domain::session::Cookie;
use crate::Result;
use async_trait::async_trait;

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
/// Reduced from the full automation set: navigate, read cookies, and run a
/// provider's one-off login page script.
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
    async fn close(&self) -> Result<()>;
}
