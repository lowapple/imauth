use crate::application::session_check::CheckSessionUseCase;
use crate::domain::session::Cookie;
use crate::domain::Platform;
use crate::ports::repository::CookieRepository;
use crate::Result;
use std::collections::HashMap;
use std::sync::Arc;

pub struct ValidationOutcome {
    pub valid: bool,
    pub verified: bool,
    pub expires_at: i64,
}

pub struct GetCookiesUseCase {
    cookies: Arc<dyn CookieRepository>,
}

impl GetCookiesUseCase {
    pub fn new(cookies: Arc<dyn CookieRepository>) -> Self {
        Self { cookies }
    }

    pub async fn execute(
        &self,
        platform: Platform,
        domains: Option<Vec<String>>,
    ) -> Result<Vec<Cookie>> {
        self.cookies
            .get(platform.as_str(), domains.as_deref())
            .await
    }
}

pub struct UpdateCookiesUseCase {
    cookies: Arc<dyn CookieRepository>,
}

impl UpdateCookiesUseCase {
    pub fn new(cookies: Arc<dyn CookieRepository>) -> Self {
        Self { cookies }
    }

    pub async fn execute(&self, platform: Platform, cookies: Vec<Cookie>) -> Result<()> {
        let cookies = platform.filter_cookies(cookies);
        self.cookies.save(platform.as_str(), &cookies).await
    }
}

pub struct ExportNetscapeUseCase {
    cookies: Arc<dyn CookieRepository>,
}

impl ExportNetscapeUseCase {
    pub fn new(cookies: Arc<dyn CookieRepository>) -> Self {
        Self { cookies }
    }

    pub async fn execute(&self, platform: Platform) -> Result<String> {
        self.cookies.export_netscape(platform.as_str()).await
    }
}

pub struct ValidateSessionUseCase {
    check: Arc<CheckSessionUseCase>,
}

impl ValidateSessionUseCase {
    pub fn new(check: Arc<CheckSessionUseCase>) -> Self {
        Self { check }
    }

    pub async fn execute(&self, platform: Platform) -> Result<ValidationOutcome> {
        let status = self.check.execute(platform, false).await?;
        Ok(ValidationOutcome {
            valid: status.valid,
            verified: status.verified,
            expires_at: status.expires_at,
        })
    }
}

pub struct GetConnectionStatusUseCase {
    check: Arc<CheckSessionUseCase>,
}

impl GetConnectionStatusUseCase {
    pub fn new(check: Arc<CheckSessionUseCase>) -> Self {
        Self { check }
    }

    pub async fn execute(&self) -> Result<HashMap<String, bool>> {
        let check = &self.check;
        let checks = Platform::ALL.iter().map(|p| async move {
            let status = check.execute(*p, false).await?;
            Ok::<_, crate::ImauthError>((p.as_str().to_string(), status.valid))
        });
        Ok(futures::future::try_join_all(checks)
            .await?
            .into_iter()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ProbeAnswer;
    use crate::ports::provider::MockProviderClient;
    use crate::ports::repository::MockCookieRepository;
    use chrono::{Duration, TimeZone, Utc};

    /// A provider that confirms every session it is asked about.
    fn signed_in_provider() -> MockProviderClient {
        let mut provider = MockProviderClient::new();
        provider.expect_get().returning(|_, _| {
            Ok(ProbeAnswer {
                status: 200,
                ..ProbeAnswer::default()
            })
        });
        provider
    }

    fn check(repo: MockCookieRepository, provider: MockProviderClient) -> Arc<CheckSessionUseCase> {
        Arc::new(CheckSessionUseCase::new(
            Arc::new(repo),
            Arc::new(provider),
            std::time::Duration::from_secs(300),
        ))
    }

    fn cookie(name: &str, domain: &str, expires_ts: Option<i64>) -> Cookie {
        Cookie {
            name: name.into(),
            value: "v".into(),
            domain: domain.into(),
            path: "/".into(),
            expires: expires_ts.and_then(|ts| chrono::Utc.timestamp_opt(ts, 0).single()),
            http_only: true,
            secure: true,
        }
    }

    #[tokio::test]
    async fn get_cookies_forwards_platform_string_and_domains() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get()
            .withf(|p, d| {
                p == "instagram" && d.map(|d| d.to_vec()) == Some(vec!["a.com".to_string()])
            })
            .return_once(|_, _| Ok(vec![]));
        let uc = GetCookiesUseCase::new(Arc::new(repo));
        let out = uc
            .execute(Platform::Instagram, Some(vec!["a.com".into()]))
            .await
            .unwrap();
        assert!(out.is_empty());
    }

    #[tokio::test]
    async fn update_cookies_discards_domains_outside_the_platform() {
        let mut repo = MockCookieRepository::new();
        repo.expect_save()
            .withf(|platform, cookies| {
                platform == "instagram"
                    && cookies.len() == 1
                    && cookies[0].domain == ".instagram.com"
            })
            .return_once(|_, _| Ok(()));
        let uc = UpdateCookiesUseCase::new(Arc::new(repo));

        uc.execute(
            Platform::Instagram,
            vec![
                cookie("sessionid", ".instagram.com", None),
                cookie("foreign", ".example.com", None),
            ],
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn validate_returns_true_with_expires_when_sessionid_present() {
        let expires_at = (Utc::now() + Duration::hours(1)).timestamp();
        let mut repo = MockCookieRepository::new();
        repo.expect_get().return_once(move |_, _| {
            Ok(vec![cookie(
                "sessionid",
                ".instagram.com",
                Some(expires_at),
            )])
        });
        let uc = ValidateSessionUseCase::new(check(repo, signed_in_provider()));
        let outcome = uc.execute(Platform::Instagram).await.unwrap();
        assert!(outcome.valid);
        assert!(outcome.verified);
        assert_eq!(outcome.expires_at, expires_at);
    }

    #[tokio::test]
    async fn validate_returns_false_when_session_cookie_missing() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get()
            .return_once(|_, _| Ok(vec![cookie("csrftoken", ".instagram.com", None)]));
        let uc = ValidateSessionUseCase::new(check(repo, signed_in_provider()));
        let outcome = uc.execute(Platform::Instagram).await.unwrap();
        assert!(!outcome.valid);
        assert_eq!(outcome.expires_at, 0);
    }

    #[tokio::test]
    async fn validate_returns_false_for_expired_session_cookie() {
        let expires_at = (Utc::now() - Duration::hours(1)).timestamp();
        let mut repo = MockCookieRepository::new();
        repo.expect_get().return_once(move |_, _| {
            Ok(vec![cookie(
                "sessionid",
                ".instagram.com",
                Some(expires_at),
            )])
        });
        let uc = ValidateSessionUseCase::new(check(repo, signed_in_provider()));

        let outcome = uc.execute(Platform::Instagram).await.unwrap();

        assert!(!outcome.valid);
        assert_eq!(outcome.expires_at, 0);
    }

    #[tokio::test]
    async fn validate_returns_false_for_session_cookie_on_wrong_domain() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get()
            .return_once(|_, _| Ok(vec![cookie("sessionid", ".example.com", None)]));
        let uc = ValidateSessionUseCase::new(check(repo, signed_in_provider()));

        let outcome = uc.execute(Platform::Instagram).await.unwrap();

        assert!(!outcome.valid);
        assert_eq!(outcome.expires_at, 0);
    }

    #[tokio::test]
    async fn connection_status_reports_both_platforms() {
        let mut repo = MockCookieRepository::new();
        repo.expect_get().returning(|platform, _| match platform {
            "instagram" => Ok(vec![cookie("sessionid", ".instagram.com", None)]),
            _ => Ok(vec![]),
        });
        let uc = GetConnectionStatusUseCase::new(check(repo, signed_in_provider()));
        let map = uc.execute().await.unwrap();
        assert_eq!(map.get("instagram"), Some(&true));
        assert_eq!(map.get("threads"), Some(&false));
    }

    #[tokio::test]
    async fn connection_status_propagates_cookie_repository_errors() {
        for failing_platform in Platform::ALL {
            let mut repo = MockCookieRepository::new();
            repo.expect_get().returning(move |platform, _| {
                if platform == failing_platform.as_str() {
                    Err(crate::ImauthError::Database(
                        failing_platform.as_str().into(),
                    ))
                } else {
                    Ok(vec![])
                }
            });
            let uc = GetConnectionStatusUseCase::new(check(repo, signed_in_provider()));

            let result = uc.execute().await;

            assert!(matches!(
                result,
                Err(crate::ImauthError::Database(message))
                    if message == failing_platform.as_str()
            ));
        }
    }
}
