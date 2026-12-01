//! reqwest-backed [`ProviderClient`].

use crate::domain::session::Cookie;
use crate::domain::set_cookie::{cookie_header, parse_set_cookie};
use crate::domain::ProbeAnswer;
use crate::ports::provider::ProviderClient;
use crate::{ImauthError, Result};
use async_trait::async_trait;
use chrono::Utc;
use std::time::Duration;

/// Desktop Chrome, matching the browser that created the session.
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// Probe pages are a few hundred KB; anything past this is not needed.
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

pub struct ReqwestProviderClient {
    http: reqwest::Client,
}

impl ReqwestProviderClient {
    pub fn new(timeout: Duration) -> Result<Self> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .user_agent(USER_AGENT)
            .build()
            .map_err(|error| ImauthError::Provider(error.to_string()))?;
        Ok(Self { http })
    }
}

#[async_trait]
impl ProviderClient for ReqwestProviderClient {
    async fn get(&self, url: &str, cookies: &[Cookie]) -> Result<ProbeAnswer> {
        let parsed =
            url::Url::parse(url).map_err(|error| ImauthError::Provider(error.to_string()))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| ImauthError::Provider(format!("no host in {url}")))?
            .to_string();
        let mut request = self
            .http
            .get(parsed.clone())
            .header(
                reqwest::header::ACCEPT,
                "text/html,application/xhtml+xml,*/*;q=0.8",
            )
            .header(reqwest::header::ACCEPT_LANGUAGE, "ko-KR,ko;q=0.9,en;q=0.8");
        if let Some(header) = cookie_header(cookies, &parsed, Utc::now()) {
            request = request.header(reqwest::header::COOKIE, header);
        }
        // reqwest errors can embed the URL; ours carry no secrets.
        let mut response = request
            .send()
            .await
            .map_err(|error| ImauthError::Provider(error.without_url().to_string()))?;

        let now = Utc::now();
        let headers = response.headers();
        let location = headers
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(|location| {
                parsed
                    .join(location)
                    .map_or_else(|_| location.to_string(), |absolute| absolute.to_string())
            });
        let set_cookies = headers
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .filter_map(|value| parse_set_cookie(value, &host, now))
            .collect();
        let status = response.status().as_u16();

        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| ImauthError::Provider(error.without_url().to_string()))?
        {
            let room = MAX_BODY_BYTES - body.len();
            body.extend_from_slice(&chunk[..chunk.len().min(room)]);
            if body.len() >= MAX_BODY_BYTES {
                break;
            }
        }

        Ok(ProbeAnswer {
            status,
            location,
            body: String::from_utf8_lossy(&body).into_owned(),
            set_cookies,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Platform, SessionVerdict};

    /// Guest requests to the real providers must read as signed out; this
    /// exercises TLS, redirects, compression, and each probe's page shape.
    #[tokio::test]
    #[ignore = "requires network access to the providers"]
    async fn live_guest_probes_read_as_signed_out() {
        let client = ReqwestProviderClient::new(Duration::from_secs(20)).unwrap();
        for platform in Platform::ALL {
            let probe = platform.session_probe();
            let answer = client.get(probe.url, &[]).await.unwrap();
            assert_eq!(
                probe.check.judge(&answer),
                SessionVerdict::SignedOut,
                "{platform:?}: HTTP {} {:?}",
                answer.status,
                answer.location
            );
        }
    }
}
