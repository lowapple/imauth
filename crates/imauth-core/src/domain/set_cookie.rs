//! The slice of RFC 6265 needed to replay stored cookies to a provider and
//! keep what it sends back, the way the browser would.

use crate::domain::session::Cookie;
use chrono::{DateTime, Duration, NaiveDateTime, Utc};

/// Chromium caps cookie lifetimes at 400 days; do the same so absurd
/// `Max-Age` values (Munpia sends ~57,000 years) stay representable.
const MAX_LIFETIME_DAYS: i64 = 400;

/// Builds the `Cookie` request header for `url` from stored cookies: matching
/// domain and path, `Secure` only over HTTPS, and not yet expired.
pub fn cookie_header(cookies: &[Cookie], url: &url::Url, now: DateTime<Utc>) -> Option<String> {
    let host = url.host_str()?.to_ascii_lowercase();
    let path = url.path();
    let https = url.scheme() == "https";
    let pairs: Vec<String> = cookies
        .iter()
        .filter(|c| c.expires.is_none_or(|expires| expires > now))
        .filter(|c| !c.secure || https)
        .filter(|c| domain_matches(&host, &c.domain))
        .filter(|c| path_matches(path, &c.path))
        .map(|c| format!("{}={}", c.name, c.value))
        .collect();
    (!pairs.is_empty()).then(|| pairs.join("; "))
}

fn domain_matches(host: &str, cookie_domain: &str) -> bool {
    let domain = cookie_domain.trim_start_matches('.').to_ascii_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    let cookie_path = if cookie_path.is_empty() {
        "/"
    } else {
        cookie_path
    };
    request_path == cookie_path
        || (request_path.starts_with(cookie_path)
            && (cookie_path.ends_with('/') || request_path[cookie_path.len()..].starts_with('/')))
}

/// Parses one `Set-Cookie` header received from `request_host`. A `Domain`
/// attribute is stored with a leading dot and a host-only cookie under the bare
/// host, matching how Chromium reports them, so updates replace the cookies
/// saved at login. Returns `None` for malformed headers and for domains the
/// host may not set.
pub fn parse_set_cookie(header: &str, request_host: &str, now: DateTime<Utc>) -> Option<Cookie> {
    let mut parts = header.split(';');
    let (name, value) = parts.next()?.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let host = request_host.to_ascii_lowercase();
    let mut cookie = Cookie {
        name: name.to_string(),
        // Quotes are part of the value and are sent back unchanged.
        value: value.trim().to_string(),
        domain: host.clone(),
        path: "/".into(),
        expires: None,
        http_only: false,
        secure: false,
    };
    let mut max_age = None;
    let mut expires = None;
    for attribute in parts {
        let (key, val) = attribute.split_once('=').unwrap_or((attribute, ""));
        let val = val.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "domain" if !val.is_empty() => {
                let domain = val.trim_start_matches('.').to_ascii_lowercase();
                if !domain_matches(&host, &domain) {
                    return None;
                }
                cookie.domain = format!(".{domain}");
            }
            "path" if val.starts_with('/') => cookie.path = val.to_string(),
            "max-age" => max_age = val.parse::<i64>().ok(),
            "expires" => expires = parse_http_date(val),
            "httponly" => cookie.http_only = true,
            "secure" => cookie.secure = true,
            _ => {}
        }
    }
    let cap = now + Duration::days(MAX_LIFETIME_DAYS);
    cookie.expires = match (max_age, expires) {
        (Some(seconds), _) if seconds <= 0 => Some(DateTime::UNIX_EPOCH),
        (Some(seconds), _) => Some(
            Duration::try_seconds(seconds)
                .and_then(|lifetime| now.checked_add_signed(lifetime))
                .map_or(cap, |at| at.min(cap)),
        ),
        (None, Some(at)) => Some(at.min(cap)),
        (None, None) => None,
    };
    Some(cookie)
}

/// Parses the `Expires` formats providers send: RFC 1123 with spaces or
/// dashes (`Wed, 02-Jun-1999 00:00:00 GMT`). Years past 9999 become the cap.
fn parse_http_date(value: &str) -> Option<DateTime<Utc>> {
    let normalized = value.replace('-', " ");
    let without_weekday = normalized
        .split_once(',')
        .map_or(normalized.as_str(), |(_, rest)| rest)
        .trim()
        .trim_end_matches("GMT")
        .trim();
    let mut fields: Vec<&str> = without_weekday.split_whitespace().collect();
    if fields.len() != 4 {
        return None;
    }
    let year = fields[2].trim_start_matches('+');
    if year.len() > 4 {
        return Some(DateTime::<Utc>::MAX_UTC);
    }
    fields[2] = year;
    let text = fields.join(" ");
    // `%Y` would read "26" as the year 26, so two-digit years take `%y`.
    let format = if year.len() <= 2 {
        "%d %b %y %H:%M:%S"
    } else {
        "%d %b %Y %H:%M:%S"
    };
    NaiveDateTime::parse_from_str(&text, format)
        .ok()
        .map(|naive| naive.and_utc())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap()
    }

    fn stored(name: &str, domain: &str, path: &str, secure: bool) -> Cookie {
        Cookie {
            name: name.into(),
            value: "v".into(),
            domain: domain.into(),
            path: path.into(),
            expires: None,
            http_only: false,
            secure,
        }
    }

    #[test]
    fn cookie_header_sends_only_cookies_the_browser_would() {
        let mut expired = stored("old", ".munpia.com", "/", false);
        expired.expires = Some(now() - Duration::seconds(1));
        let cookies = vec![
            stored("TOKEN", ".munpia.com", "/", true),
            stored("SESSION", "nssl.munpia.com", "/", false),
            stored("www_only", "www.munpia.com", "/", false),
            stored("nested", ".munpia.com", "/login/sub", false),
            stored("prefix", ".munpia.com", "/log", false),
            expired,
        ];
        let url = url::Url::parse("https://nssl.munpia.com/login").unwrap();
        assert_eq!(
            cookie_header(&cookies, &url, now()).as_deref(),
            Some("TOKEN=v; SESSION=v")
        );
        let plain = url::Url::parse("http://nssl.munpia.com/login").unwrap();
        assert_eq!(
            cookie_header(&cookies, &plain, now()).as_deref(),
            Some("SESSION=v")
        );
    }

    #[test]
    fn domain_attribute_gets_a_leading_dot_and_host_only_keeps_the_host() {
        let cookie = parse_set_cookie(
            "TOKEN=abc; Domain=munpia.com; Path=/; Secure; HttpOnly",
            "nssl.munpia.com",
            now(),
        )
        .unwrap();
        assert_eq!(cookie.domain, ".munpia.com");
        assert!(cookie.secure && cookie.http_only);
        assert_eq!(cookie.expires, None);

        let host_only = parse_set_cookie("SESSION=x; Path=/", "nssl.munpia.com", now()).unwrap();
        assert_eq!(host_only.domain, "nssl.munpia.com");
    }

    #[test]
    fn foreign_domains_are_rejected() {
        assert!(parse_set_cookie("a=b; Domain=example.com", "nssl.munpia.com", now()).is_none());
        assert!(parse_set_cookie("novalue", "munpia.com", now()).is_none());
    }

    #[test]
    fn max_age_wins_and_is_capped_at_400_days() {
        let cookie = parse_set_cookie(
            "TOKEN=x; Domain=munpia.com; Max-Age=1796170625504; Expires=Sun, 18 Apr +58945 21:08:49 GMT",
            "nssl.munpia.com",
            now(),
        )
        .unwrap();
        assert_eq!(cookie.expires, Some(now() + Duration::days(400)));

        let short = parse_set_cookie(
            "a=b; Max-Age=60; Expires=Wed, 02-Jun-1999 00:00:00 GMT",
            "x.com",
            now(),
        )
        .unwrap();
        assert_eq!(short.expires, Some(now() + Duration::seconds(60)));
    }

    #[test]
    fn quoted_values_keep_their_quotes() {
        let cookie = parse_set_cookie("a=\"b c\"; Path=/", "x.com", now()).unwrap();
        assert_eq!(cookie.value, "\"b c\"");
    }

    #[test]
    fn two_digit_expiry_years_are_recent() {
        let cookie =
            parse_set_cookie("a=b; Expires=Wed, 02-Dec-26 00:17:05 GMT", "x.com", now()).unwrap();
        assert_eq!(
            cookie.expires,
            Some(Utc.with_ymd_and_hms(2026, 12, 2, 0, 17, 5).unwrap())
        );
    }

    #[test]
    fn deletions_expire_the_cookie() {
        for header in [
            "NID_AUT=deleted; expires=Wed, 02-Jun-1999 00:00:00 GMT; domain=.naver.com",
            "SESSION=; Max-Age=0; Expires=Thu, 1 Jan 1970 00:00:00 GMT",
        ] {
            let cookie = parse_set_cookie(header, "nid.naver.com", now()).unwrap();
            assert!(cookie.expires.unwrap() <= now(), "{header}");
        }
    }

    #[test]
    fn expires_dates_parse_with_spaces_or_dashes() {
        let cookie = parse_set_cookie(
            "NPK=1; expires=Wed, 02-Dec-2026 00:17:05 GMT; Max-Age=86400",
            "novelpia.com",
            now(),
        )
        .unwrap();
        assert_eq!(cookie.expires, Some(now() + Duration::days(1)));
        let spaced = parse_set_cookie(
            "UAID=1; Expires=Mon, 01 Mar 2027 00:17:05 GMT",
            "munpia.com",
            now(),
        )
        .unwrap();
        assert_eq!(
            spaced.expires,
            Some(Utc.with_ymd_and_hms(2027, 3, 1, 0, 17, 5).unwrap())
        );
    }
}
