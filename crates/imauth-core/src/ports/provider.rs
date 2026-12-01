use crate::domain::session::Cookie;
use crate::domain::ProbeAnswer;
use crate::Result;
use async_trait::async_trait;

/// Plain HTTP access to a provider, used to check and refresh stored sessions
/// without starting the browser.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait ProviderClient: Send + Sync {
    /// GETs `url` once without following redirects, sending the stored
    /// cookies that apply to it. `Set-Cookie` headers come back parsed.
    async fn get(&self, url: &str, cookies: &[Cookie]) -> Result<ProbeAnswer>;
}
