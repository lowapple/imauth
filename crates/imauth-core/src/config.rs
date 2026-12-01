use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_grpc_addr")]
    pub grpc_addr: String,
    #[serde(default)]
    pub tls_cert_path: Option<PathBuf>,
    #[serde(default)]
    pub tls_key_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserConfig {
    #[serde(default = "default_cdp_url")]
    pub cdp_url: String,
    /// Comma-separated CDP URLs for pooled Chrome instances.
    /// When set, overrides `cdp_url`.
    #[serde(default)]
    pub cdp_urls: Option<String>,
    #[serde(default = "default_max_pool_size")]
    pub max_pool_size: usize,
    #[serde(default = "default_page_timeout_secs")]
    pub page_timeout_secs: u64,
    /// Comma-separated browser viewer URLs, one per Chrome instance.
    #[serde(default)]
    pub viewer_urls: Option<String>,
    #[serde(default = "default_login_timeout_secs")]
    pub login_timeout_secs: u64,
    #[serde(default = "default_page_timeout_secs")]
    pub acquire_timeout_secs: u64,
    #[serde(default = "default_page_timeout_secs")]
    pub connect_timeout_secs: u64,
    #[serde(default = "default_max_pending_logins")]
    pub max_pending_logins: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionConfig {
    /// How often stored sessions are checked with their provider, which also
    /// keeps the cookies the provider reissues. 0 turns the refresh off.
    #[serde(default = "default_session_refresh_interval_secs")]
    pub refresh_interval_secs: u64,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            refresh_interval_secs: default_session_refresh_interval_secs(),
        }
    }
}

fn default_session_refresh_interval_secs() -> u64 {
    6 * 60 * 60
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StorageConfig {
    #[serde(default = "default_data_dir")]
    pub data_dir: PathBuf,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecurityConfig {
    pub encryption_key: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BitwardenConfig {
    #[serde(default)]
    pub items: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub browser: BrowserConfig,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub security: SecurityConfig,
    #[serde(default)]
    pub session: SessionConfig,
    #[serde(default)]
    pub bitwarden: BitwardenConfig,
}

fn default_grpc_addr() -> String {
    "0.0.0.0:50051".to_string()
}

fn default_cdp_url() -> String {
    "http://127.0.0.1:9222".to_string()
}

fn default_max_pool_size() -> usize {
    3
}

fn default_page_timeout_secs() -> u64 {
    30
}

fn default_login_timeout_secs() -> u64 {
    300
}

fn default_max_pending_logins() -> usize {
    8
}

fn default_data_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".imauth")
        .join("data")
}

fn expand_tilde(path: PathBuf) -> PathBuf {
    let Some(s) = path.to_str() else { return path };
    let Some(rest) = s.strip_prefix("~/") else {
        return path;
    };
    match dirs::home_dir() {
        Some(home) => home.join(rest),
        None => path,
    }
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            cdp_url: default_cdp_url(),
            cdp_urls: None,
            max_pool_size: default_max_pool_size(),
            page_timeout_secs: default_page_timeout_secs(),
            viewer_urls: None,
            login_timeout_secs: default_login_timeout_secs(),
            acquire_timeout_secs: default_page_timeout_secs(),
            connect_timeout_secs: default_page_timeout_secs(),
            max_pending_logins: default_max_pending_logins(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server: ServerConfig {
                grpc_addr: default_grpc_addr(),
                tls_cert_path: None,
                tls_key_path: None,
            },
            browser: BrowserConfig::default(),
            storage: StorageConfig {
                data_dir: default_data_dir(),
            },
            security: SecurityConfig {
                encryption_key: None,
            },
            session: SessionConfig::default(),
            bitwarden: BitwardenConfig::default(),
        }
    }
}

impl Config {
    pub fn from_file(path: &std::path::Path) -> crate::Result<Self> {
        let mut cfg = if path.exists() {
            let content = std::fs::read_to_string(path).map_err(|e| {
                crate::ImauthError::Config(format!("Failed to read config file: {e}"))
            })?;
            toml::from_str(&content)
                .map_err(|e| crate::ImauthError::Config(format!("Failed to parse config: {e}")))?
        } else {
            Self::default()
        };

        cfg.apply_env_overrides();
        Ok(cfg)
    }

    fn apply_env_overrides(&mut self) {
        if let Ok(addr) = std::env::var("IMAUTH_GRPC_ADDR") {
            self.server.grpc_addr = addr;
        }
        if let Ok(path) = std::env::var("IMAUTH_TLS_CERT_PATH") {
            self.server.tls_cert_path = normalize_path(path);
        }
        if let Ok(path) = std::env::var("IMAUTH_TLS_KEY_PATH") {
            self.server.tls_key_path = normalize_path(path);
        }
        if let Ok(url) = std::env::var("IMAUTH_CDP_URL") {
            self.browser.cdp_url = url;
        }
        if let Ok(urls) = std::env::var("IMAUTH_CDP_URLS") {
            self.browser.cdp_urls = Some(urls);
        }
        if let Ok(key) = std::env::var("IMAUTH_ENCRYPTION_KEY") {
            self.security.encryption_key = Some(key);
        }
        if let Ok(dir) = std::env::var("IMAUTH_DATA_DIR") {
            self.storage.data_dir = PathBuf::from(dir);
        }
        if let Ok(urls) = std::env::var("IMAUTH_BROWSER_VIEWER_URLS") {
            self.browser.viewer_urls = Some(urls);
        }
        if let Ok(secs) = std::env::var("IMAUTH_LOGIN_TIMEOUT_SECS") {
            if let Ok(s) = secs.parse() {
                self.browser.login_timeout_secs = s;
            }
        }
        for (name, setting) in [
            (
                "IMAUTH_BROWSER_ACQUIRE_TIMEOUT_SECS",
                &mut self.browser.acquire_timeout_secs,
            ),
            (
                "IMAUTH_CDP_CONNECT_TIMEOUT_SECS",
                &mut self.browser.connect_timeout_secs,
            ),
            (
                "IMAUTH_PAGE_TIMEOUT_SECS",
                &mut self.browser.page_timeout_secs,
            ),
        ] {
            if let Ok(value) = std::env::var(name) {
                if let Ok(seconds) = value.parse() {
                    *setting = seconds;
                }
            }
        }
        if let Ok(value) = std::env::var("IMAUTH_SESSION_REFRESH_INTERVAL_SECS") {
            if let Ok(seconds) = value.parse() {
                self.session.refresh_interval_secs = seconds;
            }
        }
        if let Ok(value) = std::env::var("IMAUTH_MAX_PENDING_LOGINS") {
            if let Ok(count) = value.parse() {
                self.browser.max_pending_logins = count;
            }
        }
        if self.security.encryption_key.as_deref() == Some("") {
            self.security.encryption_key = None;
        }
        self.storage.data_dir = expand_tilde(std::mem::take(&mut self.storage.data_dir));
    }

    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        cfg.apply_env_overrides();
        cfg
    }

    pub fn grpc_addr(&self) -> &str {
        &self.server.grpc_addr
    }

    pub fn tls_identity_paths(
        &self,
    ) -> crate::Result<Option<(&std::path::Path, &std::path::Path)>> {
        match (
            self.server.tls_cert_path.as_deref(),
            self.server.tls_key_path.as_deref(),
        ) {
            (None, None) => Ok(None),
            (Some(cert), Some(key)) => Ok(Some((cert, key))),
            (Some(_), None) | (None, Some(_)) => Err(crate::ImauthError::Config(
                "TLS certificate and key paths must be configured together".to_string(),
            )),
        }
    }

    pub fn cdp_url(&self) -> &str {
        &self.browser.cdp_url
    }

    /// Returns parsed CDP URLs for pooled Chrome instances.
    /// Falls back to single `cdp_url` if `cdp_urls` is not set.
    pub fn cdp_urls(&self) -> Vec<String> {
        if let Some(ref urls) = self.browser.cdp_urls {
            urls.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        } else {
            vec![self.browser.cdp_url.clone()]
        }
    }

    pub fn browser_viewer_urls(&self) -> Vec<String> {
        if let Some(ref urls) = self.browser.viewer_urls {
            urls.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        } else {
            vec![]
        }
    }

    pub fn max_pool_size(&self) -> usize {
        self.browser.max_pool_size
    }

    pub fn page_timeout_secs(&self) -> u64 {
        self.browser.page_timeout_secs
    }

    pub fn login_timeout_secs(&self) -> u64 {
        self.browser.login_timeout_secs
    }

    pub fn db_path(&self) -> PathBuf {
        self.storage.data_dir.join("imauth.db")
    }

    pub fn encryption_key(&self) -> Option<&str> {
        self.security.encryption_key.as_deref()
    }
}

fn normalize_path(value: String) -> Option<PathBuf> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Env vars are process-global, and `apply_env_overrides` reads several at
    // once. Serialize tests that touch them so cargo's multi-threaded runner
    // doesn't cause flakes. We accept poisoned locks because a panicking test
    // shouldn't poison every later test in the same module.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn lock_env() -> std::sync::MutexGuard<'static, ()> {
        match ENV_LOCK.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        }
    }

    fn clear_env() {
        for k in [
            "IMAUTH_GRPC_ADDR",
            "IMAUTH_TLS_CERT_PATH",
            "IMAUTH_TLS_KEY_PATH",
            "IMAUTH_CDP_URL",
            "IMAUTH_CDP_URLS",
            "IMAUTH_ENCRYPTION_KEY",
            "IMAUTH_DATA_DIR",
            "IMAUTH_BROWSER_VIEWER_URLS",
            "IMAUTH_LOGIN_TIMEOUT_SECS",
            "IMAUTH_BROWSER_ACQUIRE_TIMEOUT_SECS",
            "IMAUTH_CDP_CONNECT_TIMEOUT_SECS",
            "IMAUTH_PAGE_TIMEOUT_SECS",
            "IMAUTH_MAX_PENDING_LOGINS",
            "IMAUTH_SESSION_REFRESH_INTERVAL_SECS",
        ] {
            std::env::remove_var(k);
        }
    }

    #[test]
    fn omitted_browser_section_keeps_nonzero_machine_budgets() {
        let cfg: Config = toml::from_str("").unwrap();
        assert_eq!(cfg.browser.acquire_timeout_secs, 30);
        assert_eq!(cfg.browser.connect_timeout_secs, 30);
        assert_eq!(cfg.browser.page_timeout_secs, 30);
        assert_eq!(cfg.browser.login_timeout_secs, 300);
        assert_eq!(cfg.browser.max_pending_logins, 8);
        assert_eq!(cfg.session.refresh_interval_secs, 6 * 60 * 60);
    }

    #[test]
    fn session_refresh_interval_env_overrides_and_zero_disables() {
        let _guard = lock_env();
        clear_env();

        std::env::set_var("IMAUTH_SESSION_REFRESH_INTERVAL_SECS", "0");
        assert_eq!(Config::from_env().session.refresh_interval_secs, 0);
        std::env::set_var("IMAUTH_SESSION_REFRESH_INTERVAL_SECS", "not-a-number");
        assert_eq!(
            Config::from_env().session.refresh_interval_secs,
            6 * 60 * 60
        );

        clear_env();
    }

    #[test]
    fn browser_timeouts_and_pending_limit_accept_toml_overrides() {
        let cfg: Config = toml::from_str("[browser]\nacquire_timeout_secs=4\nconnect_timeout_secs=9\npage_timeout_secs=6\nmax_pending_logins=0").unwrap();
        assert_eq!(cfg.browser.acquire_timeout_secs, 4);
        assert_eq!(cfg.browser.connect_timeout_secs, 9);
        assert_eq!(cfg.browser.page_timeout_secs, 6);
        assert_eq!(cfg.browser.max_pending_logins, 0);
    }

    #[test]
    fn config_default_has_expected_values() {
        let cfg = Config::default();
        assert_eq!(cfg.grpc_addr(), "0.0.0.0:50051");
        assert_eq!(cfg.cdp_url(), "http://127.0.0.1:9222");
        assert_eq!(cfg.max_pool_size(), 3);
        assert_eq!(cfg.page_timeout_secs(), 30);
        assert!(cfg.encryption_key().is_none());
    }

    #[test]
    fn config_derived_paths_join_correctly() {
        let mut cfg = Config::default();
        cfg.storage.data_dir = PathBuf::from("/tmp/imauth-test");
        assert_eq!(cfg.db_path(), PathBuf::from("/tmp/imauth-test/imauth.db"));
    }

    #[test]
    fn from_file_with_missing_path_returns_defaults() {
        let _guard = lock_env();
        clear_env();

        let missing = std::env::temp_dir().join("imauth-does-not-exist-xyz.toml");
        let _ = std::fs::remove_file(&missing);

        let cfg = Config::from_file(&missing).unwrap();
        assert_eq!(cfg.grpc_addr(), "0.0.0.0:50051");
        assert_eq!(cfg.cdp_url(), "http://127.0.0.1:9222");
    }

    #[test]
    fn from_file_parses_partial_toml_and_fills_defaults() {
        let _guard = lock_env();
        clear_env();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            r#"
[server]
grpc_addr = "127.0.0.1:9999"

[browser]
max_pool_size = 7
"#,
        )
        .unwrap();

        let cfg = Config::from_file(&path).unwrap();
        assert_eq!(cfg.grpc_addr(), "127.0.0.1:9999");
        assert_eq!(cfg.max_pool_size(), 7);
        // Unset fields within a present section fall back to per-field defaults.
        assert_eq!(cfg.cdp_url(), "http://127.0.0.1:9222");
        assert_eq!(cfg.page_timeout_secs(), 30);
    }

    #[test]
    fn from_file_reports_parse_error_as_config_error() {
        let _guard = lock_env();
        clear_env();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.toml");
        std::fs::write(&path, "this is = not = valid = toml = at all").unwrap();

        let err = Config::from_file(&path).unwrap_err();
        match err {
            crate::ImauthError::Config(msg) => {
                assert!(
                    msg.contains("Failed to parse"),
                    "expected parse error, got: {msg}"
                );
            }
            other => panic!("expected Config error, got {other:?}"),
        }
    }

    #[test]
    fn env_overrides_apply_after_file_load() {
        let _guard = lock_env();
        clear_env();

        std::env::set_var("IMAUTH_GRPC_ADDR", "10.0.0.1:7000");
        std::env::set_var("IMAUTH_CDP_URL", "http://chrome:9223");
        std::env::set_var(
            "IMAUTH_CDP_URLS",
            "http://chrome-0:9223,http://chrome-1:9223",
        );
        std::env::set_var(
            "IMAUTH_BROWSER_VIEWER_URLS",
            "http://localhost:6101/index.html,http://localhost:6102/index.html",
        );
        std::env::set_var("IMAUTH_ENCRYPTION_KEY", "test-key-from-env");
        std::env::set_var("IMAUTH_DATA_DIR", "/var/lib/imauth-test");

        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.toml");
        let cfg = Config::from_file(&missing).unwrap();

        assert_eq!(cfg.grpc_addr(), "10.0.0.1:7000");
        assert_eq!(cfg.cdp_url(), "http://chrome:9223");
        assert_eq!(
            cfg.cdp_urls(),
            vec!["http://chrome-0:9223", "http://chrome-1:9223"]
        );
        assert_eq!(
            cfg.browser_viewer_urls(),
            vec![
                "http://localhost:6101/index.html",
                "http://localhost:6102/index.html"
            ]
        );
        assert_eq!(cfg.encryption_key(), Some("test-key-from-env"));
        assert_eq!(cfg.storage.data_dir, PathBuf::from("/var/lib/imauth-test"));

        clear_env();
    }

    #[test]
    fn empty_encryption_key_env_is_normalized_to_none() {
        let _guard = lock_env();
        clear_env();

        std::env::set_var("IMAUTH_ENCRYPTION_KEY", "");

        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.toml");
        let cfg = Config::from_file(&missing).unwrap();

        // Empty string env var is treated as "not set".
        assert!(cfg.encryption_key().is_none());

        clear_env();
    }

    #[test]
    fn tilde_in_data_dir_is_expanded_to_home() {
        let _guard = lock_env();
        clear_env();

        std::env::set_var("IMAUTH_DATA_DIR", "~/imauth-tilde-test");
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.toml");
        let cfg = Config::from_file(&missing).unwrap();

        let expanded = cfg.storage.data_dir;
        if let Some(home) = dirs::home_dir() {
            assert_eq!(expanded, home.join("imauth-tilde-test"));
        } else {
            // No home dir available — fall through to the original path.
            assert_eq!(expanded, PathBuf::from("~/imauth-tilde-test"));
        }

        clear_env();
    }

    #[test]
    fn absolute_data_dir_is_left_alone() {
        let _guard = lock_env();
        clear_env();

        std::env::set_var("IMAUTH_DATA_DIR", "/srv/imauth-abs");
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.toml");
        let cfg = Config::from_file(&missing).unwrap();
        assert_eq!(cfg.storage.data_dir, PathBuf::from("/srv/imauth-abs"));

        clear_env();
    }

    #[test]
    fn config_round_trips_through_toml() {
        let original = Config::default();
        let serialized = toml::to_string_pretty(&original).unwrap();
        let parsed: Config = toml::from_str(&serialized).unwrap();
        assert_eq!(parsed.grpc_addr(), original.grpc_addr());
        assert_eq!(parsed.cdp_url(), original.cdp_url());
        assert_eq!(parsed.max_pool_size(), original.max_pool_size());
    }

    #[test]
    fn tls_identity_paths_returns_none_when_tls_is_not_configured() {
        // Given: the default plaintext configuration.
        let cfg = Config::default();

        // When: TLS identity paths are resolved.
        let paths = cfg.tls_identity_paths().unwrap();

        // Then: TLS remains disabled.
        assert!(paths.is_none());
    }

    #[test]
    fn tls_identity_paths_returns_pair_when_both_paths_are_configured() {
        // Given: matching server certificate and key paths.
        let mut cfg = Config::default();
        cfg.server.tls_cert_path = Some(PathBuf::from("server.pem"));
        cfg.server.tls_key_path = Some(PathBuf::from("server.key"));

        // When: TLS identity paths are resolved.
        let paths = cfg.tls_identity_paths().unwrap().unwrap();

        // Then: the exact configured pair is returned.
        assert_eq!(paths.0, std::path::Path::new("server.pem"));
        assert_eq!(paths.1, std::path::Path::new("server.key"));
    }

    #[test]
    fn tls_identity_paths_rejects_an_unpaired_certificate() {
        // Given: only a server certificate path.
        let mut cfg = Config::default();
        cfg.server.tls_cert_path = Some(PathBuf::from("server.pem"));

        // When: TLS identity paths are resolved.
        let error = cfg.tls_identity_paths().unwrap_err();

        // Then: configuration fails before the server starts.
        assert!(error.to_string().contains("TLS certificate and key"));
    }

    #[test]
    fn tls_identity_paths_rejects_an_unpaired_key() {
        // Given: only a server private-key path.
        let mut cfg = Config::default();
        cfg.server.tls_key_path = Some(PathBuf::from("server.key"));

        // When: TLS identity paths are resolved.
        let error = cfg.tls_identity_paths().unwrap_err();

        // Then: configuration fails before the server starts.
        assert!(error.to_string().contains("TLS certificate and key"));
    }
}
