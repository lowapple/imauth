use crate::domain::session::Cookie;
use chrono::Utc;

const KEEP_SIGNED_IN_NAVER: &str = "(() => { const box = document.getElementById('loginStay'); if (!box) { return false; } if (!box.checked) { box.click(); } return box.checked; })()";
const KEEP_SIGNED_IN_MUNPIA: &str = "(() => { const box = document.getElementById('isAutoLogin'); if (!box) { return false; } if (!box.checked) { box.click(); } return box.checked; })()";
/// Gnuboard stores cookies under md5(name); this is md5("ck_auto"), the
/// auto-login key issued only when "자동로그인" is on.
const NOVELPIA_MEMBER_SCRIPT: &str = r"[...document.scripts].some((script) => /\bconst mem_no\s*=\s*[1-9]/.test(script.textContent))";
const CINEASTE_AUTO_LOGIN_COOKIE: &str = "a3e94372a6379bc1ae3698dfdf38595b";
/// md5("ck_mb_id"): the member ID Gnuboard stores next to the auto-login key.
const CINEASTE_ACCOUNT_COOKIE: &str = "6e1280981e1dfd9169c5dea9c28ff2e3";

/// A provider request used to check a stored session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionProbe {
    pub url: &'static str,
    pub check: SessionCheck,
    pub via: ProbeVia,
}

/// How the probe request is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeVia {
    /// One plain HTTP request with the stored cookies.
    Http,
    /// The imauth browser opens the page with its own profile, for sites a
    /// plain request cannot pass (bot checks).
    Browser,
}

/// How a probe answer shows whether the session is signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCheck {
    /// The page answers 2xx when signed in and redirects to a URL containing
    /// `login_marker` when not.
    PageRequiresLogin { login_marker: &'static str },
    /// The login page answers 2xx (the form) when signed out and redirects to
    /// a URL starting with `signed_in_prefix` when signed in.
    LoginPageRedirectsAway { signed_in_prefix: &'static str },
    /// The 2xx page declares the member number after `prefix`; 0 means guest.
    MemberNumber { prefix: &'static str },
    /// The 2xx page links to `signed_in` (a logout link) for members and to
    /// `signed_out` (a login link) for guests.
    PageMarkers {
        signed_in: &'static str,
        signed_out: &'static str,
    },
}

/// What the provider said about a stored session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionVerdict {
    SignedIn,
    SignedOut,
    /// The answer did not match either shape (an outage, a bot challenge, a
    /// changed page). Nothing is concluded from it.
    Unknown(String),
}

/// The parts of a probe answer a [`SessionCheck`] reads.
#[derive(Debug, Clone, Default)]
pub struct ProbeAnswer {
    pub status: u16,
    pub location: Option<String>,
    pub body: String,
    pub set_cookies: Vec<Cookie>,
}

impl SessionCheck {
    pub fn judge(&self, answer: &ProbeAnswer) -> SessionVerdict {
        let redirect = (300..400).contains(&answer.status);
        let ok = (200..300).contains(&answer.status);
        let location = answer.location.as_deref().unwrap_or("");
        match *self {
            SessionCheck::PageRequiresLogin { login_marker } => {
                if ok {
                    SessionVerdict::SignedIn
                } else if redirect && location.contains(login_marker) {
                    SessionVerdict::SignedOut
                } else {
                    unknown(answer)
                }
            }
            SessionCheck::LoginPageRedirectsAway { signed_in_prefix } => {
                if ok {
                    SessionVerdict::SignedOut
                } else if redirect && location.starts_with(signed_in_prefix) {
                    SessionVerdict::SignedIn
                } else {
                    unknown(answer)
                }
            }
            SessionCheck::MemberNumber { prefix } => {
                if !ok {
                    return unknown(answer);
                }
                let Some(start) = answer.body.find(prefix) else {
                    return unknown(answer);
                };
                let rest = answer.body[start + prefix.len()..].trim_start_matches(['"', '\'']);
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                match digits.parse::<u64>() {
                    Ok(0) => SessionVerdict::SignedOut,
                    Ok(_) => SessionVerdict::SignedIn,
                    Err(_) => unknown(answer),
                }
            }
            SessionCheck::PageMarkers {
                signed_in,
                signed_out,
            } => {
                if !ok {
                    unknown(answer)
                } else if answer.body.contains(signed_in) {
                    SessionVerdict::SignedIn
                } else if answer.body.contains(signed_out) {
                    SessionVerdict::SignedOut
                } else {
                    unknown(answer)
                }
            }
        }
    }
}

fn unknown(answer: &ProbeAnswer) -> SessionVerdict {
    // Drop the query: redirect parameters can carry tokens.
    SessionVerdict::Unknown(match answer.location.as_deref() {
        Some(location) => format!(
            "unexpected HTTP {} to {}",
            answer.status,
            location.split(['?', '#']).next().unwrap_or("")
        ),
        None => format!("unexpected HTTP {}", answer.status),
    })
}

/// Whether `url` is plain https on one of `hosts` (exact host match, default
/// port, no credentials).
pub fn url_in_hosts(hosts: &[&str], url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| {
            let host = host.to_ascii_lowercase();
            hosts.iter().any(|allowed| *allowed == host)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Instagram,
    Threads,
    Naver,
    Novelpia,
    Munpia,
    Cineaste,
}

impl Platform {
    pub const ALL: &'static [Platform] = &[
        Platform::Instagram,
        Platform::Threads,
        Platform::Naver,
        Platform::Novelpia,
        Platform::Munpia,
        Platform::Cineaste,
    ];

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "instagram" => Some(Platform::Instagram),
            "threads" => Some(Platform::Threads),
            "naver" => Some(Platform::Naver),
            "novelpia" => Some(Platform::Novelpia),
            "munpia" => Some(Platform::Munpia),
            "cineaste" => Some(Platform::Cineaste),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Platform::Instagram => "instagram",
            Platform::Threads => "threads",
            Platform::Naver => "naver",
            Platform::Novelpia => "novelpia",
            Platform::Munpia => "munpia",
            Platform::Cineaste => "cineaste",
        }
    }

    pub fn login_url(&self) -> &'static str {
        match self {
            Platform::Instagram | Platform::Threads => "https://www.instagram.com/accounts/login/",
            Platform::Naver => "https://nid.naver.com/nidlogin.login",
            Platform::Novelpia => "https://novelpia.com/login/",
            Platform::Munpia => "https://nssl.munpia.com/login",
            Platform::Cineaste => "https://cineaste.co.kr/bbs/login.php",
        }
    }

    /// A page expression that is `true` only for a signed-in member, for
    /// providers whose session cookies can outlive the server session.
    /// Novelpia keeps AUTOLOGIN, LOGINKEY and USERKEY in the browser after it
    /// has dropped the session; its pages then declare `const mem_no = 0`.
    /// Login completion requires this as well as the cookies.
    pub fn login_member_script(&self) -> Option<&'static str> {
        match self {
            Platform::Novelpia => Some(NOVELPIA_MEMBER_SCRIPT),
            _ => None,
        }
    }

    /// Script run once after the login page loads: opens a login form the URL
    /// alone does not show, and turns on the site's "keep me signed in" box so
    /// the session cookies outlive the browser. Failures are ignored: the user
    /// can still do either by hand.
    pub fn login_page_script(&self) -> Option<&'static str> {
        match self {
            // novelpia.com/login/ renders the home page; the form is the
            // #member_login_modal dialog opened by member_login_modal_on().
            // Its email login always issues the long-lived AUTOLOGIN cookie and
            // has no keep-signed-in box.
            Platform::Novelpia => Some(
                "(() => { if (typeof member_login_modal_on === 'function') { member_login_modal_on(); return true; } return false; })()",
            ),
            // "로그인 상태 유지" is off by default; without it NID_AUT and
            // NID_SES are browser-session cookies. A click runs the page's own
            // handler, which also flips the field value to "on".
            Platform::Naver => Some(KEEP_SIGNED_IN_NAVER),
            // "자동 로그인" is on by default; keep it on.
            Platform::Munpia => Some(KEEP_SIGNED_IN_MUNPIA),
            // Cineaste's form may arrive after a browser challenge. Its
            // script is installed before navigation and initializes the form.
            Platform::Cineaste | Platform::Instagram | Platform::Threads => None,
        }
    }

    /// Request whose answer tells whether the stored cookies are still signed
    /// in at the provider, and how to read that answer.
    pub fn session_probe(&self) -> SessionProbe {
        match self {
            // Signed-out requests redirect to /accounts/login/?next=…
            Platform::Instagram | Platform::Threads => SessionProbe {
                url: "https://www.instagram.com/accounts/edit/",
                check: SessionCheck::PageRequiresLogin {
                    login_marker: "/accounts/login",
                },
                via: ProbeVia::Http,
            },
            // Signed-out requests redirect to nidlogin.login?mode=form and
            // expire NID_AUT/NID_SES.
            Platform::Naver => SessionProbe {
                url: "https://nid.naver.com/user2/help/myInfo",
                check: SessionCheck::PageRequiresLogin {
                    login_marker: "nidlogin.login",
                },
                via: ProbeVia::Http,
            },
            // Every page renders for guests; the page script declares
            // `const mem_no = 0` for them and the member number otherwise.
            Platform::Novelpia => SessionProbe {
                url: "https://novelpia.com/",
                check: SessionCheck::MemberNumber {
                    prefix: "const mem_no = ",
                },
                via: ProbeVia::Http,
            },
            // The login page shows the form to guests and redirects members to
            // www.munpia.com, reissuing TOKEN on the way.
            Platform::Munpia => SessionProbe {
                url: "https://nssl.munpia.com/login",
                check: SessionCheck::LoginPageRedirectsAway {
                    signed_in_prefix: "https://www.munpia.com/",
                },
                via: ProbeVia::Http,
            },
            // Plain requests get the Turnstile bot check (HTTP 403), so the
            // browser opens the home page; its header links to logout.php for
            // members and to login.php for guests.
            Platform::Cineaste => SessionProbe {
                url: "https://cineaste.co.kr/",
                check: SessionCheck::PageMarkers {
                    signed_in: "/bbs/logout.php",
                    signed_out: "/bbs/login.php",
                },
                via: ProbeVia::Browser,
            },
        }
    }

    pub fn cookie_domains(&self) -> &'static [&'static str] {
        match self {
            Platform::Instagram | Platform::Threads => {
                &[".instagram.com", ".threads.net", ".threads.com"]
            }
            Platform::Naver => &[".naver.com", ".nid.naver.com"],
            Platform::Novelpia => &[".novelpia.com"],
            Platform::Munpia => &[".munpia.com"],
            Platform::Cineaste => &[".cineaste.co.kr"],
        }
    }

    pub fn session_cookie_name(&self) -> &'static str {
        match self {
            Platform::Instagram | Platform::Threads => "sessionid",
            Platform::Naver => "NID_AUT",
            Platform::Novelpia => "AUTOLOGIN",
            Platform::Munpia => "TOKEN",
            Platform::Cineaste => CINEASTE_AUTO_LOGIN_COOKIE,
        }
    }

    /// Cookie that names the signed-in account, for platforms whose session
    /// is checked in the shared browser: the browser's cookies are kept only
    /// when this cookie matches the stored session's.
    pub fn account_cookie_name(&self) -> Option<&'static str> {
        match self {
            Platform::Cineaste => Some(CINEASTE_ACCOUNT_COOKIE),
            _ => None,
        }
    }

    /// Hosts the browser fetch may open for this platform (exact match, https
    /// only). Empty means the platform has no browser fetch.
    pub fn browser_fetch_hosts(&self) -> &'static [&'static str] {
        match self {
            Platform::Cineaste => &["cineaste.co.kr", "www.cineaste.co.kr"],
            // Blog posts, their mobile pages, and attachment downloads.
            Platform::Naver => &[
                "blog.naver.com",
                "m.blog.naver.com",
                "download.blog.naver.com",
            ],
            Platform::Instagram | Platform::Threads | Platform::Novelpia | Platform::Munpia => &[],
        }
    }

    /// Whether the browser fetch may open `url` for this platform.
    pub fn allows_browser_fetch(&self, url: &url::Url) -> bool {
        url_in_hosts(self.browser_fetch_hosts(), url)
    }

    /// The platform whose browser fetch hosts include `url`'s host.
    pub fn for_browser_fetch(url: &url::Url) -> Option<Platform> {
        Platform::ALL
            .iter()
            .copied()
            .find(|platform| platform.allows_browser_fetch(url))
    }

    fn cookie_matches_domain(&self, cookie: &Cookie) -> bool {
        let cookie_domain = cookie.domain.trim_start_matches('.').to_ascii_lowercase();
        self.cookie_domains().iter().any(|allow| {
            let allow = allow.trim_start_matches('.').to_ascii_lowercase();
            cookie_domain == allow || cookie_domain.ends_with(&format!(".{allow}"))
        })
    }

    pub fn filter_cookies(&self, cookies: Vec<Cookie>) -> Vec<Cookie> {
        cookies
            .into_iter()
            .filter(|c| self.cookie_matches_domain(c))
            .collect()
    }

    pub fn session_cookie<'a>(&self, cookies: &'a [Cookie]) -> Option<&'a Cookie> {
        if *self == Platform::Novelpia {
            let login_key = self.active_cookie(cookies, "LOGINKEY")?;
            if login_key.value.is_empty()
                || self
                    .active_cookie(cookies, "USERKEY")
                    .is_none_or(|cookie| cookie.value.is_empty())
            {
                return None;
            }

            return self
                .active_cookie(cookies, "AUTOLOGIN")
                .filter(|cookie| !cookie.value.is_empty())
                .or_else(|| {
                    self.active_cookie(cookies, "ISLOGIN")
                        .filter(|cookie| cookie.value == "1")
                });
        }

        let name = self.session_cookie_name();
        self.active_cookie(cookies, name)
    }

    pub fn has_session_cookie(&self, cookies: &[Cookie]) -> bool {
        self.session_cookie(cookies).is_some()
    }

    fn active_cookie<'a>(&self, cookies: &'a [Cookie], name: &str) -> Option<&'a Cookie> {
        cookies.iter().find(|cookie| {
            cookie.name == name
                && self.cookie_matches_domain(cookie)
                && cookie.expires.is_none_or(|expires| expires > Utc::now())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    fn cookie(name: &str, domain: &str) -> Cookie {
        Cookie {
            name: name.into(),
            value: "v".into(),
            domain: domain.into(),
            path: "/".into(),
            expires: Some(Utc::now() + Duration::hours(1)),
            http_only: false,
            secure: true,
        }
    }

    #[test]
    fn from_str_round_trips_for_all_variants() {
        for p in Platform::ALL {
            assert_eq!(Platform::from_str(p.as_str()), Some(*p));
        }
    }

    #[test]
    fn from_str_is_case_insensitive() {
        assert_eq!(Platform::from_str("Instagram"), Some(Platform::Instagram));
        assert_eq!(Platform::from_str("THREADS"), Some(Platform::Threads));
        assert_eq!(Platform::from_str("NAVER"), Some(Platform::Naver));
    }

    #[test]
    fn from_str_returns_none_for_unknown() {
        assert_eq!(Platform::from_str("twitter"), None);
        assert_eq!(Platform::from_str(""), None);
    }

    #[test]
    fn naver_has_correct_cookie_domains() {
        let domains = Platform::Naver.cookie_domains();
        assert!(domains.contains(&".naver.com"));
        assert!(domains.contains(&".nid.naver.com"));
    }

    #[test]
    fn naver_session_cookie_name_is_nid_aut() {
        assert_eq!(Platform::Naver.session_cookie_name(), "NID_AUT");
    }

    #[test]
    fn naver_login_url() {
        assert_eq!(
            Platform::Naver.login_url(),
            "https://nid.naver.com/nidlogin.login"
        );
    }

    #[test]
    fn naver_filter_cookies_keeps_matching_domains() {
        let cookies = vec![
            cookie("NID_AUT", ".naver.com"),
            cookie("foo", "example.com"),
            cookie("NID_SES", ".nid.naver.com"),
        ];
        let kept = Platform::Naver.filter_cookies(cookies);
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().any(|c| c.name == "NID_AUT"));
        assert!(kept.iter().any(|c| c.name == "NID_SES"));
    }

    #[test]
    fn naver_has_session_cookie_true_when_present() {
        let cookies = vec![cookie("NID_AUT", ".naver.com")];
        assert!(Platform::Naver.has_session_cookie(&cookies));
    }

    #[test]
    fn naver_has_session_cookie_false_for_wrong_domain() {
        let cookies = vec![cookie("NID_AUT", ".example.com")];
        assert!(!Platform::Naver.has_session_cookie(&cookies));
    }

    #[test]
    fn filter_cookies_keeps_only_matching_domains() {
        let cookies = vec![
            cookie("sessionid", ".instagram.com"),
            cookie("foo", "example.com"),
            cookie("bar", ".threads.net"),
        ];
        let kept = Platform::Instagram.filter_cookies(cookies);
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().any(|c| c.domain == ".instagram.com"));
        assert!(kept.iter().any(|c| c.domain == ".threads.net"));
    }

    #[test]
    fn filter_cookies_strips_leading_dot_when_matching() {
        let cookies = vec![cookie("sessionid", "instagram.com")];
        let kept = Platform::Instagram.filter_cookies(cookies);
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn filter_cookies_keeps_matching_subdomains() {
        let cookies = vec![
            cookie("sessionid", "www.instagram.com"),
            cookie("bar", "m.threads.net"),
        ];
        let kept = Platform::Threads.filter_cookies(cookies);
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().any(|c| c.domain == "www.instagram.com"));
        assert!(kept.iter().any(|c| c.domain == "m.threads.net"));
    }

    #[test]
    fn has_session_cookie_accepts_matching_subdomain() {
        let cookies = vec![cookie("sessionid", "www.instagram.com")];
        assert!(Platform::Threads.has_session_cookie(&cookies));
    }

    #[test]
    fn has_session_cookie_returns_true_when_sessionid_present() {
        let cookies = vec![cookie("sessionid", ".instagram.com")];
        assert!(Platform::Instagram.has_session_cookie(&cookies));
    }

    #[test]
    fn has_session_cookie_ignores_wrong_domain() {
        let cookies = vec![cookie("sessionid", ".example.com")];
        assert!(!Platform::Instagram.has_session_cookie(&cookies));
    }

    #[test]
    fn has_session_cookie_false_for_other_cookie_name() {
        let cookies = vec![cookie("csrftoken", ".instagram.com")];
        assert!(!Platform::Instagram.has_session_cookie(&cookies));
    }

    #[test]
    fn has_session_cookie_false_when_expired() {
        let mut session_cookie = cookie("sessionid", ".instagram.com");
        session_cookie.expires = Some(Utc::now() - Duration::seconds(1));

        assert!(!Platform::Instagram.has_session_cookie(&[session_cookie]));
    }

    #[test]
    fn has_session_cookie_accepts_session_cookie_without_expiry() {
        let mut session_cookie = cookie("sessionid", ".instagram.com");
        session_cookie.expires = None;

        assert!(Platform::Instagram.has_session_cookie(&[session_cookie]));
    }

    #[test]
    fn novelpia_login_url_and_cookie_domain() {
        assert_eq!(
            Platform::Novelpia.login_url(),
            "https://novelpia.com/login/"
        );
        assert_eq!(Platform::Novelpia.cookie_domains(), &[".novelpia.com"]);
    }

    #[test]
    fn novelpia_script_opens_its_login_form() {
        let script = Platform::Novelpia
            .login_page_script()
            .expect("novelpia script");
        assert!(script.contains("member_login_modal_on()"));
        assert!(script.contains("typeof member_login_modal_on === 'function'"));
    }

    #[test]
    fn keep_signed_in_scripts_click_only_unchecked_boxes() {
        for (platform, id) in [
            (Platform::Naver, "loginStay"),
            (Platform::Munpia, "isAutoLogin"),
        ] {
            let script = platform.login_page_script().expect("script");
            assert!(
                script.contains(&format!("getElementById('{id}')")),
                "{platform:?}"
            );
            assert!(
                script.contains("if (!box.checked) { box.click(); }"),
                "{platform:?}"
            );
        }
        assert_eq!(Platform::Instagram.login_page_script(), None);
        assert_eq!(Platform::Threads.login_page_script(), None);
    }

    fn answer(status: u16, location: Option<&str>, body: &str) -> ProbeAnswer {
        ProbeAnswer {
            status,
            location: location.map(str::to_string),
            body: body.into(),
            set_cookies: vec![],
        }
    }

    #[test]
    fn page_requiring_login_reads_200_as_signed_in_and_login_redirect_as_signed_out() {
        let check = Platform::Instagram.session_probe().check;
        assert_eq!(
            check.judge(&answer(200, None, "")),
            SessionVerdict::SignedIn
        );
        assert_eq!(
            check.judge(&answer(
                302,
                Some("https://www.instagram.com/accounts/login/?next=x"),
                ""
            )),
            SessionVerdict::SignedOut
        );
        let naver = Platform::Naver.session_probe().check;
        assert_eq!(
            naver.judge(&answer(
                302,
                Some("https://nid.naver.com/nidlogin.login?mode=form&url=x"),
                ""
            )),
            SessionVerdict::SignedOut
        );
    }

    #[test]
    fn unexpected_answers_are_unknown_and_omit_the_query() {
        let check = Platform::Instagram.session_probe().check;
        let SessionVerdict::Unknown(message) = check.judge(&answer(
            302,
            Some("https://www.instagram.com/challenge/?token=secret"),
            "",
        )) else {
            panic!("expected unknown");
        };
        assert!(message.contains("/challenge/"));
        assert!(!message.contains("secret"));
        assert!(matches!(
            check.judge(&answer(503, None, "")),
            SessionVerdict::Unknown(_)
        ));
    }

    #[test]
    fn munpia_login_page_redirecting_away_means_signed_in() {
        let check = Platform::Munpia.session_probe().check;
        assert_eq!(
            check.judge(&answer(302, Some("https://www.munpia.com/"), "")),
            SessionVerdict::SignedIn
        );
        assert_eq!(
            check.judge(&answer(200, None, "<form>")),
            SessionVerdict::SignedOut
        );
        assert!(matches!(
            check.judge(&answer(
                302,
                Some("https://nssl.munpia.com/login?err=1"),
                ""
            )),
            SessionVerdict::Unknown(_)
        ));
        for elsewhere in [
            "https://www.munpia.com.evil.test/",
            "https://nssl.munpia.com/maintenance",
        ] {
            assert!(matches!(
                check.judge(&answer(302, Some(elsewhere), "")),
                SessionVerdict::Unknown(_)
            ));
        }
    }

    #[test]
    fn novelpia_member_number_tells_members_from_guests() {
        let check = Platform::Novelpia.session_probe().check;
        assert_eq!(
            check.judge(&answer(200, None, "x; const mem_no = 2954617; y")),
            SessionVerdict::SignedIn
        );
        assert_eq!(
            check.judge(&answer(200, None, "const mem_no = \"2954617\";")),
            SessionVerdict::SignedIn
        );
        assert_eq!(
            check.judge(&answer(200, None, "const mem_no = 0;")),
            SessionVerdict::SignedOut
        );
        assert!(matches!(
            check.judge(&answer(200, None, "no marker")),
            SessionVerdict::Unknown(_)
        ));
        assert!(matches!(
            check.judge(&answer(500, None, "const mem_no = 1;")),
            SessionVerdict::Unknown(_)
        ));
    }

    #[test]
    fn novelpia_session_cookie_name_is_autologin() {
        assert_eq!(Platform::Novelpia.session_cookie_name(), "AUTOLOGIN");
    }

    #[test]
    fn novelpia_rejects_anonymous_bootstrap_cookies() {
        let cookies = vec![
            cookie("LOGINKEY", ".novelpia.com"),
            cookie("USERKEY", ".novelpia.com"),
        ];
        assert!(!Platform::Novelpia.has_session_cookie(&cookies));
    }

    #[test]
    fn novelpia_has_session_cookie_when_autologin_session_is_present() {
        let cookies = vec![
            cookie("LOGINKEY", ".novelpia.com"),
            cookie("USERKEY", ".novelpia.com"),
            cookie("AUTOLOGIN", ".novelpia.com"),
        ];
        assert!(Platform::Novelpia.has_session_cookie(&cookies));
    }

    #[test]
    fn novelpia_has_session_cookie_when_current_login_marker_is_present() {
        let cookies = vec![
            cookie("LOGINKEY", ".novelpia.com"),
            cookie("USERKEY", ".novelpia.com"),
            Cookie {
                value: "1".into(),
                ..cookie("ISLOGIN", ".novelpia.com")
            },
        ];
        assert!(Platform::Novelpia.has_session_cookie(&cookies));
    }

    #[test]
    fn novelpia_rejects_invalid_current_login_marker() {
        let cookies = vec![
            cookie("LOGINKEY", ".novelpia.com"),
            cookie("USERKEY", ".novelpia.com"),
            Cookie {
                value: "0".into(),
                ..cookie("ISLOGIN", ".novelpia.com")
            },
        ];
        assert!(!Platform::Novelpia.has_session_cookie(&cookies));
    }

    #[test]
    fn novelpia_rejects_autologin_without_identity_cookies() {
        let cookies = vec![cookie("AUTOLOGIN", ".novelpia.com")];
        assert!(!Platform::Novelpia.has_session_cookie(&cookies));
    }

    #[test]
    fn novelpia_filter_cookies_keeps_only_novelpia_domains() {
        let cookies = vec![
            cookie("LOGINKEY", ".novelpia.com"),
            cookie("USERKEY", "novelpia.com"),
            cookie("foo", "example.com"),
        ];
        let kept = Platform::Novelpia.filter_cookies(cookies);
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().all(|c| c.name != "foo"));
    }

    #[test]
    fn munpia_login_url_and_cookie_domain() {
        assert_eq!(
            Platform::Munpia.login_url(),
            "https://nssl.munpia.com/login"
        );
        assert_eq!(Platform::Munpia.cookie_domains(), &[".munpia.com"]);
    }

    #[test]
    fn munpia_session_cookie_name_is_token() {
        assert_eq!(Platform::Munpia.session_cookie_name(), "TOKEN");
    }

    #[test]
    fn munpia_has_session_cookie_accepts_login_subdomain() {
        let cookies = vec![cookie("TOKEN", ".nssl.munpia.com")];
        assert!(Platform::Munpia.has_session_cookie(&cookies));
    }
}
