//! Pure parts of the browser fetch: recognizing a bot check on a page and
//! naming a downloaded file.

use percent_encoding::percent_decode_str;
use serde::Deserialize;

/// Finds a checkbox bot check on the page. Returns JSON `null` or
/// `{kind, solved, puzzle, x, y}` with the checkbox's viewport position.
///
/// - Cloudflare Turnstile (`.cf-turnstile`, the site-wide bot check on
///   cineaste.co.kr): its widget lives in a closed shadow root, so the click
///   goes to the checkbox position inside the container. A pass makes the
///   site submit its form and leave the page, so "solved" is never seen here.
/// - Google reCAPTCHA v2 (`.g-recaptcha`, cineaste.co.kr's per-download
///   "자동수집방지" form): solved when `grecaptcha.getResponse()` has a token;
///   `puzzle` is true while the image challenge is open.
pub const CHALLENGE_SCRIPT: &str = r#"(() => {
  const turnstile = document.querySelector('.cf-turnstile');
  if (turnstile) {
    const r = turnstile.getBoundingClientRect();
    return { kind: 'turnstile', solved: false, puzzle: false, x: r.left + 24, y: r.top + r.height / 2 };
  }
  const recaptcha = document.querySelector('.g-recaptcha');
  if (recaptcha) {
    const r = recaptcha.getBoundingClientRect();
    let solved = false;
    try { solved = !!(window.grecaptcha && grecaptcha.getResponse && grecaptcha.getResponse()); } catch (e) {}
    const puzzle = Array.from(document.querySelectorAll('iframe[src*="/recaptcha/api2/bframe"], iframe[src*="/recaptcha/enterprise/bframe"]'))
      .some((frame) => {
        const box = frame.getBoundingClientRect();
        let node = frame;
        while (node && node !== document.body) {
          const style = getComputedStyle(node);
          if (style.visibility === 'hidden' || style.display === 'none' || style.opacity === '0') { return false; }
          node = node.parentElement;
        }
        return box.width > 100 && box.height > 100;
      });
    return { kind: 'recaptcha', solved, puzzle, x: r.left + 27, y: r.top + Math.min(39, r.height / 2) };
  }
  return null;
})()"#;

/// Submits the form holding a solved reCAPTCHA, running its submit handler.
pub const SUBMIT_CHALLENGE_SCRIPT: &str = r#"(() => {
  const widget = document.querySelector('.g-recaptcha');
  const form = widget && widget.closest('form');
  if (!form) { return false; }
  if (form.requestSubmit) { form.requestSubmit(); } else { form.submit(); }
  return true;
})()"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChallengeKind {
    Turnstile,
    Recaptcha,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Challenge {
    pub kind: ChallengeKind,
    pub solved: bool,
    /// An image puzzle is open; it is left to the user.
    pub puzzle: bool,
    pub x: f64,
    pub y: f64,
}

/// Reads [`CHALLENGE_SCRIPT`]'s JSON result: `Ok(None)` only when the page
/// has no bot check, an error when the result cannot be read.
pub fn parse_challenge(json: &str) -> Result<Option<Challenge>, serde_json::Error> {
    serde_json::from_str::<Option<Challenge>>(json)
}

/// The file name from `Content-Disposition` (`filename*` first, then
/// `filename`), else the last URL path segment. Path separators and control
/// characters are removed so the name cannot point elsewhere.
pub fn file_name(content_disposition: Option<&str>, url: &str) -> String {
    let from_header = content_disposition.and_then(disposition_file_name);
    let name = from_header.unwrap_or_else(|| {
        let path = url.split(['?', '#']).next().unwrap_or("");
        let segment = path.rsplit('/').next().unwrap_or("");
        percent_decode_str(segment).decode_utf8_lossy().into_owned()
    });
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if matches!(c, '/' | '\\') { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim().to_string();
    if cleaned.is_empty() {
        "download".into()
    } else {
        cleaned
    }
}

fn disposition_file_name(header: &str) -> Option<String> {
    let parameters: Vec<(String, String)> = split_parameters(header)
        .into_iter()
        .filter_map(|part| {
            let (key, value) = part.split_once('=')?;
            Some((key.trim().to_ascii_lowercase(), value.trim().to_string()))
        })
        .collect();
    if let Some((_, value)) = parameters.iter().find(|(key, _)| key == "filename*") {
        // RFC 5987: charset'language'percent-encoded
        let value = value.trim_matches('"');
        let encoded = value.splitn(3, '\'').nth(2).unwrap_or(value);
        let decoded = percent_decode_str(encoded).decode_utf8_lossy().into_owned();
        if !decoded.is_empty() {
            return Some(decoded);
        }
    }
    let (_, value) = parameters.iter().find(|(key, _)| key == "filename")?;
    let value = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
        .replace("\\\"", "\"");
    // Some servers percent-encode plain `filename`; decoding a name without
    // escapes leaves it unchanged.
    let decoded = percent_decode_str(&value).decode_utf8_lossy().into_owned();
    (!decoded.is_empty()).then_some(decoded)
}

/// Splits on `;` outside double quotes.
fn split_parameters(header: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in header.chars() {
        if escaped {
            current.push(c);
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => {
                current.push(c);
                escaped = true;
            }
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            ';' if !quoted => parts.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    parts.push(current);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_filename_star_wins_over_plain_filename() {
        let header = "attachment; filename=\"NANA－S1－BD.zip\"; filename*=UTF-8''NANA%EF%BC%8DS1%EF%BC%8DBD.zip";
        assert_eq!(file_name(Some(header), "https://x/y"), "NANA－S1－BD.zip");
    }

    #[test]
    fn plain_filename_is_unquoted_and_percent_decoded() {
        assert_eq!(
            file_name(
                Some("attachment; filename=\"%EC%9E%90%EB%A7%89 1.smi\""),
                "https://x/y"
            ),
            "자막 1.smi"
        );
        assert_eq!(
            file_name(Some("attachment; filename=a;b.srt"), "https://x/y"),
            "a"
        );
        assert_eq!(
            file_name(Some("attachment; filename=\"a;b.srt\""), "https://x/y"),
            "a;b.srt"
        );
    }

    #[test]
    fn url_segment_is_the_fallback() {
        assert_eq!(
            file_name(
                None,
                "https://download.blog.naver.com/open/abc/Cat%27s%20Eye.zip?x=1"
            ),
            "Cat's Eye.zip"
        );
        assert_eq!(file_name(Some("inline"), "https://x/"), "download");
    }

    #[test]
    fn names_cannot_escape_their_directory() {
        assert_eq!(
            file_name(
                Some("attachment; filename=\"../../etc/passwd\""),
                "https://x/y"
            ),
            "_.._etc_passwd"
        );
        assert_eq!(
            file_name(Some("attachment; filename=\"a\u{7}b\\c\""), "https://x/y"),
            "ab_c"
        );
        assert_eq!(
            file_name(Some("attachment; filename=\"..\""), "https://x/y"),
            "download"
        );
    }

    #[test]
    fn challenge_json_is_parsed() {
        assert_eq!(parse_challenge("null").unwrap(), None);
        assert!(parse_challenge("not json").is_err());
        assert!(parse_challenge(r#"{"kind":"other"}"#).is_err());
        let challenge = parse_challenge(
            r#"{"kind":"recaptcha","solved":true,"puzzle":false,"x":33.0,"y":135.0}"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(challenge.kind, ChallengeKind::Recaptcha);
        assert!(challenge.solved && !challenge.puzzle);
        assert_eq!(
            parse_challenge(r#"{"kind":"turnstile","solved":false,"puzzle":false,"x":1,"y":2}"#)
                .unwrap()
                .unwrap()
                .kind,
            ChallengeKind::Turnstile
        );
    }
}
