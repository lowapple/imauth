//! Asks the provider whether stored cookies are still signed in, and keeps the
//! cookies it reissues on the way.

use crate::domain::session::Cookie;
use crate::domain::{Platform, ProbeVia, SessionVerdict};
use crate::ports::provider::ProviderClient;
use crate::ports::repository::CookieRepository;
use crate::Result;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStatus {
    /// Signed in as far as imauth can tell: the provider confirmed it, or it
    /// could not be asked and a live session cookie is stored.
    pub valid: bool,
    /// The provider answered; `valid` is its verdict rather than a guess from
    /// stored cookies.
    pub verified: bool,
    pub expires_at: i64,
    /// Why the provider's answer could not be read, when it could not.
    pub detail: Option<String>,
}

struct CachedVerdict {
    fingerprint: u64,
    checked_at: Instant,
    verdict: SessionVerdict,
}

pub struct CheckSessionUseCase {
    cookies: Arc<dyn CookieRepository>,
    provider: Arc<dyn ProviderClient>,
    /// Opens probe pages in the imauth browser ([`ProbeVia::Browser`]).
    browser_provider: Option<Arc<dyn ProviderClient>>,
    cache_ttl: Duration,
    cache: Mutex<HashMap<Platform, CachedVerdict>>,
}

impl CheckSessionUseCase {
    pub fn new(
        cookies: Arc<dyn CookieRepository>,
        provider: Arc<dyn ProviderClient>,
        cache_ttl: Duration,
    ) -> Self {
        Self {
            cookies,
            provider,
            browser_provider: None,
            cache_ttl,
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_browser_provider(mut self, provider: Arc<dyn ProviderClient>) -> Self {
        self.browser_provider = Some(provider);
        self
    }

    /// Checks one platform. A verdict for the same stored session is reused
    /// for `cache_ttl` unless `fresh`; a new login or cookie update changes the
    /// session cookie and so forces a new check.
    pub async fn execute(&self, platform: Platform, fresh: bool) -> Result<SessionStatus> {
        let mut cookies = self.cookies.get(platform.as_str(), None).await?;
        if !platform.has_session_cookie(&cookies) {
            return Ok(SessionStatus {
                valid: false,
                verified: false,
                expires_at: 0,
                detail: None,
            });
        }

        let cached = (!fresh)
            .then(|| self.cached(platform, fingerprint(platform, &cookies)))
            .flatten();
        let verdict = match cached {
            Some(verdict) => verdict,
            None => {
                let probe = platform.session_probe();
                let provider = match probe.via {
                    ProbeVia::Http => Some(&self.provider),
                    ProbeVia::Browser => self.browser_provider.as_ref(),
                };
                let answer = match provider {
                    Some(provider) => provider.get(probe.url, &cookies).await,
                    None => Err(crate::ImauthError::Provider(
                        "no browser to check this session with".into(),
                    )),
                };
                let verdict = match answer {
                    Ok(answer) => {
                        let verdict = probe.check.judge(&answer);
                        if !matches!(verdict, SessionVerdict::Unknown(_)) {
                            // The provider answered as itself, so keep what it
                            // set, including expiries that end a dead session.
                            let updates = platform.filter_cookies(answer.set_cookies);
                            if !updates.is_empty() {
                                // A login may have stored a new session while
                                // the request was out. Its cookies win, and this
                                // verdict was about the old session.
                                let current = self.cookies.get(platform.as_str(), None).await?;
                                if fingerprint(platform, &current)
                                    != fingerprint(platform, &cookies)
                                {
                                    return Ok(changed_during_check(platform, &current));
                                }
                                self.cookies.save(platform.as_str(), &updates).await?;
                                merge(&mut cookies, updates);
                            }
                        }
                        verdict
                    }
                    Err(error) => SessionVerdict::Unknown(error.to_string()),
                };
                if let SessionVerdict::Unknown(detail) = &verdict {
                    tracing::warn!(platform = platform.as_str(), %detail, "session check inconclusive");
                }
                self.remember(platform, fingerprint(platform, &cookies), verdict.clone());
                verdict
            }
        };

        let session_cookie = platform.session_cookie(&cookies);
        let (valid, verified, detail) = match verdict {
            SessionVerdict::SignedIn => (session_cookie.is_some(), true, None),
            SessionVerdict::SignedOut => (false, true, None),
            SessionVerdict::Unknown(detail) => (session_cookie.is_some(), false, Some(detail)),
        };
        Ok(SessionStatus {
            valid,
            verified,
            expires_at: session_cookie
                .filter(|_| valid)
                .and_then(|cookie| cookie.expires)
                .map(|at| at.timestamp())
                .unwrap_or(0),
            detail,
        })
    }

    /// Checks every platform that has a stored session, bypassing the cache, so
    /// providers see regular use and reissue expiring cookies.
    pub async fn refresh_all(&self) -> Vec<(Platform, Result<SessionStatus>)> {
        let checks = Platform::ALL
            .iter()
            .map(|platform| async move { (*platform, self.execute(*platform, true).await) });
        futures::future::join_all(checks).await
    }

    fn cached(&self, platform: Platform, fingerprint: u64) -> Option<SessionVerdict> {
        let cache = self
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache
            .get(&platform)
            .filter(|entry| {
                entry.fingerprint == fingerprint && entry.checked_at.elapsed() < self.cache_ttl
            })
            .map(|entry| entry.verdict.clone())
    }

    fn remember(&self, platform: Platform, fingerprint: u64, verdict: SessionVerdict) {
        let mut cache = self
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.insert(
            platform,
            CachedVerdict {
                fingerprint,
                checked_at: Instant::now(),
                verdict,
            },
        );
    }
}

/// Reports a session replaced during a check from its stored cookies without
/// concluding anything; the next call checks it with the provider.
fn changed_during_check(platform: Platform, cookies: &[Cookie]) -> SessionStatus {
    let session_cookie = platform.session_cookie(cookies);
    SessionStatus {
        valid: session_cookie.is_some(),
        verified: false,
        expires_at: session_cookie
            .and_then(|cookie| cookie.expires)
            .map(|at| at.timestamp())
            .unwrap_or(0),
        detail: Some("stored session changed during the check".into()),
    }
}

/// Identifies the stored session without keeping its value around.
fn fingerprint(platform: Platform, cookies: &[Cookie]) -> u64 {
    let mut hasher = DefaultHasher::new();
    if let Some(cookie) = platform.session_cookie(cookies) {
        (&cookie.name, &cookie.domain, &cookie.value).hash(&mut hasher);
    }
    hasher.finish()
}

/// Applies updates the way the repository upserts them: by name and domain.
fn merge(cookies: &mut Vec<Cookie>, updates: Vec<Cookie>) {
    for update in updates {
        match cookies
            .iter_mut()
            .find(|cookie| cookie.name == update.name && cookie.domain == update.domain)
        {
            Some(existing) => *existing = update,
            None => cookies.push(update),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ProbeAnswer;
    use crate::ports::provider::MockProviderClient;
    use crate::ports::repository::MockCookieRepository;
    use chrono::{DateTime, Duration as ChronoDuration, Utc};

    fn cookie(name: &str, value: &str, expires: Option<DateTime<Utc>>) -> Cookie {
        Cookie {
            name: name.into(),
            value: value.into(),
            domain: ".munpia.com".into(),
            path: "/".into(),
            expires,
            http_only: true,
            secure: true,
        }
    }

    fn redirect(location: &str, set_cookies: Vec<Cookie>) -> ProbeAnswer {
        ProbeAnswer {
            status: 302,
            location: Some(location.into()),
            body: String::new(),
            set_cookies,
        }
    }

    fn use_case(repo: MockCookieRepository, provider: MockProviderClient) -> CheckSessionUseCase {
        CheckSessionUseCase::new(Arc::new(repo), Arc::new(provider), Duration::from_secs(300))
    }

    #[tokio::test]
    async fn signed_in_answer_keeps_reissued_cookies_and_reports_their_expiry() {
        let old = Utc::now() + ChronoDuration::days(1);
        let renewed = Utc::now() + ChronoDuration::days(90);
        let mut repo = MockCookieRepository::new();
        repo.expect_get()
            .returning(move |_, _| Ok(vec![cookie("TOKEN", "old", Some(old))]));
        repo.expect_save()
            .withf(|platform, cookies| {
                platform == "munpia"
                    && cookies.len() == 1
                    && cookies[0].name == "TOKEN"
                    && cookies[0].value == "new"
            })
            .times(1)
            .returning(|_, _| Ok(()));
        let mut provider = MockProviderClient::new();
        provider
            .expect_get()
            .withf(|url, cookies| url == "https://nssl.munpia.com/login" && cookies.len() == 1)
            .times(1)
            .returning(move |_, _| {
                Ok(redirect(
                    "https://www.munpia.com/",
                    vec![
                        cookie("TOKEN", "new", Some(renewed)),
                        Cookie {
                            domain: ".example.com".into(),
                            ..cookie("foreign", "x", None)
                        },
                    ],
                ))
            });

        let status = use_case(repo, provider)
            .execute(Platform::Munpia, false)
            .await
            .unwrap();

        assert!(status.valid && status.verified);
        assert_eq!(status.expires_at, renewed.timestamp());
    }

    #[tokio::test]
    async fn a_login_during_the_check_keeps_its_new_cookies() {
        let mut repo = MockCookieRepository::new();
        let mut calls = 0;
        repo.expect_get().returning(move |_, _| {
            calls += 1;
            let value = if calls == 1 { "old" } else { "from-new-login" };
            Ok(vec![cookie("TOKEN", value, None)])
        });
        repo.expect_save().never();
        let mut provider = MockProviderClient::new();
        provider.expect_get().returning(|_, _| {
            Ok(redirect(
                "https://www.munpia.com/",
                vec![cookie("TOKEN", "reissued-old", None)],
            ))
        });

        let status = use_case(repo, provider)
            .execute(Platform::Munpia, false)
            .await
            .unwrap();

        assert!(status.valid && !status.verified);
    }

    #[tokio::test]
    async fn signed_out_answer_is_invalid_even_with_a_live_cookie() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get()
            .returning(|_, _| Ok(vec![cookie("TOKEN", "v", None)]));
        let mut provider = MockProviderClient::new();
        provider.expect_get().returning(|_, _| {
            Ok(ProbeAnswer {
                status: 200,
                ..ProbeAnswer::default()
            })
        });

        let status = use_case(repo, provider)
            .execute(Platform::Munpia, false)
            .await
            .unwrap();

        assert_eq!(
            status,
            SessionStatus {
                valid: false,
                verified: true,
                expires_at: 0,
                detail: None
            }
        );
    }

    #[tokio::test]
    async fn unreachable_provider_falls_back_to_stored_cookies_and_keeps_them() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get()
            .returning(|_, _| Ok(vec![cookie("TOKEN", "v", None)]));
        repo.expect_save().never();
        let mut provider = MockProviderClient::new();
        provider
            .expect_get()
            .returning(|_, _| Err(crate::ImauthError::Provider("timed out".into())));

        let status = use_case(repo, provider)
            .execute(Platform::Munpia, false)
            .await
            .unwrap();

        assert!(status.valid && !status.verified);
        assert!(status.detail.unwrap().contains("timed out"));
    }

    #[tokio::test]
    async fn unknown_answers_do_not_store_their_cookies() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get()
            .returning(|_, _| Ok(vec![cookie("TOKEN", "v", None)]));
        repo.expect_save().never();
        let mut provider = MockProviderClient::new();
        provider.expect_get().returning(|_, _| {
            Ok(redirect(
                "https://nssl.munpia.com/login?error",
                vec![cookie("TOKEN", "challenge", None)],
            ))
        });

        let status = use_case(repo, provider)
            .execute(Platform::Munpia, false)
            .await
            .unwrap();

        assert!(status.valid && !status.verified);
    }

    fn cineaste_session() -> Vec<Cookie> {
        vec![Cookie {
            domain: ".cineaste.co.kr".into(),
            ..cookie(Platform::Cineaste.session_cookie_name(), "v", None)
        }]
    }

    #[tokio::test]
    async fn browser_probes_go_to_the_browser_provider() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get().returning(|_, _| Ok(cineaste_session()));
        let mut http = MockProviderClient::new();
        http.expect_get().never();
        let mut browser = MockProviderClient::new();
        browser
            .expect_get()
            .withf(|url, _| url == "https://cineaste.co.kr/")
            .times(1)
            .returning(|_, _| {
                Ok(ProbeAnswer {
                    status: 200,
                    body: "<a href=\"/bbs/login.php\">로그인</a>".into(),
                    ..ProbeAnswer::default()
                })
            });

        let status = use_case(repo, http)
            .with_browser_provider(Arc::new(browser))
            .execute(Platform::Cineaste, false)
            .await
            .unwrap();

        assert!(!status.valid && status.verified);
    }

    #[tokio::test]
    async fn a_browser_probe_without_a_browser_is_inconclusive() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get().returning(|_, _| Ok(cineaste_session()));
        let mut http = MockProviderClient::new();
        http.expect_get().never();

        let status = use_case(repo, http)
            .execute(Platform::Cineaste, false)
            .await
            .unwrap();

        assert!(status.valid && !status.verified);
    }

    #[tokio::test]
    async fn no_stored_session_skips_the_provider() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get().returning(|_, _| Ok(vec![]));
        let mut provider = MockProviderClient::new();
        provider.expect_get().never();

        let status = use_case(repo, provider)
            .execute(Platform::Instagram, false)
            .await
            .unwrap();

        assert!(!status.valid && !status.verified);
    }

    #[tokio::test]
    async fn cached_verdict_is_reused_until_fresh_is_requested() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get()
            .returning(|_, _| Ok(vec![cookie("TOKEN", "v", None)]));
        let mut provider = MockProviderClient::new();
        provider
            .expect_get()
            .times(2)
            .returning(|_, _| Ok(redirect("https://www.munpia.com/", vec![])));
        let check = use_case(repo, provider);

        check.execute(Platform::Munpia, false).await.unwrap();
        check.execute(Platform::Munpia, false).await.unwrap();
        check.execute(Platform::Munpia, true).await.unwrap();
    }

    #[tokio::test]
    async fn a_new_session_cookie_is_checked_again() {
        let mut repo = MockCookieRepository::new();
        let mut calls = 0;
        repo.expect_get().returning(move |_, _| {
            calls += 1;
            let value = if calls == 1 { "first" } else { "second" };
            Ok(vec![cookie("TOKEN", value, None)])
        });
        let mut provider = MockProviderClient::new();
        provider
            .expect_get()
            .times(2)
            .returning(|_, _| Ok(redirect("https://www.munpia.com/", vec![])));
        let check = use_case(repo, provider);

        check.execute(Platform::Munpia, false).await.unwrap();
        check.execute(Platform::Munpia, false).await.unwrap();
    }
}
