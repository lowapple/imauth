//! CDP `Fetch` interception for pages that fetch on a platform's behalf.
//!
//! Every document request is paused. Main-frame requests outside the allowed
//! hosts fail (redirects included, since each hop is a new request). When file
//! capture is on, a main-frame response that is a file is read through
//! `Fetch.takeResponseBodyAsStream` with a size cap and then aborted, so the
//! bytes come from the browser's own network stack (its cookies, TLS, and
//! referrer) and nothing is written to the browser's download folder.

use crate::domain::platform::url_in_hosts;
use crate::ports::browser::{CapturedFile, FetchGuard};
use crate::{ImauthError, Result};
use base64::Engine;
use chromiumoxide::cdp::browser_protocol::fetch::{
    ContinueRequestParams, EnableParams, EventRequestPaused, FailRequestParams, HeaderEntry,
    RequestPattern, RequestStage, TakeResponseBodyAsStreamParams,
};
use chromiumoxide::cdp::browser_protocol::io::{CloseParams, ReadParams};
use chromiumoxide::cdp::browser_protocol::network::{ErrorReason, ResourceType};
use chromiumoxide::cdp::browser_protocol::page::{
    EventJavascriptDialogOpening, HandleJavaScriptDialogParams,
};
use chromiumoxide::page::Page;
use futures::StreamExt;
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;

const READ_CHUNK_BYTES: i64 = 1024 * 1024;

/// What the interception task has seen; read by the page driver.
#[derive(Debug, Default)]
pub(crate) struct GuardShared {
    /// Set by `start_navigation`, cleared by the navigation's final (non
    /// redirect) main-frame response or by its failure.
    pub navigation_pending: bool,
    pub navigation_error: Option<String>,
    pub http_status: Option<u16>,
    pub blocked_url: Option<String>,
    pub dialog: Option<String>,
    pub file: Option<Result<CapturedFile>>,
}

pub(crate) struct GuardTask {
    pub shared: Arc<Mutex<GuardShared>>,
    task: JoinHandle<()>,
}

impl Drop for GuardTask {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(crate) fn lock(shared: &Mutex<GuardShared>) -> std::sync::MutexGuard<'_, GuardShared> {
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) async fn install(page: &Page, guard: FetchGuard) -> Result<GuardTask> {
    let browser_error = |error: chromiumoxide::error::CdpError| {
        ImauthError::Browser(format!("fetch guard setup failed: {error}"))
    };
    let mut paused = page
        .event_listener::<EventRequestPaused>()
        .await
        .map_err(browser_error)?;
    let mut dialogs = page
        .event_listener::<EventJavascriptDialogOpening>()
        .await
        .map_err(browser_error)?;
    let pattern = |stage| RequestPattern {
        url_pattern: Some("*".into()),
        resource_type: Some(ResourceType::Document),
        request_stage: Some(stage),
    };
    page.execute(EnableParams {
        patterns: Some(vec![
            pattern(RequestStage::Request),
            pattern(RequestStage::Response),
        ]),
        handle_auth_requests: None,
    })
    .await
    .map_err(browser_error)?;

    let shared = Arc::new(Mutex::new(GuardShared::default()));
    let task_shared = shared.clone();
    let page = page.clone();
    let main_frame = page.target_id().as_ref().to_string();
    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                event = paused.next() => {
                    let Some(event) = event else { break };
                    let is_main = event.frame_id.as_ref() == main_frame;
                    if let Err(error) = on_paused(&page, &event, is_main, guard, &task_shared).await {
                        // A frame that went away (an ad iframe replaced while
                        // the page loads) takes its paused request with it.
                        if error.to_string().contains("Invalid InterceptionId") {
                            tracing::debug!(%error, "paused request already gone");
                        } else {
                            tracing::warn!(%error, "fetch guard could not handle a paused request");
                        }
                    }
                }
                dialog = dialogs.next() => {
                    let Some(dialog) = dialog else { break };
                    lock(&task_shared).dialog = Some(dialog.message.clone());
                    if let Err(error) = page.execute(HandleJavaScriptDialogParams::new(true)).await {
                        tracing::warn!(%error, "fetch guard could not dismiss a dialog");
                    }
                }
            }
        }
    });
    Ok(GuardTask { shared, task })
}

async fn on_paused(
    page: &Page,
    event: &EventRequestPaused,
    is_main: bool,
    guard: FetchGuard,
    shared: &Mutex<GuardShared>,
) -> Result<()> {
    let request_id = event.request_id.clone();
    let response_stage =
        event.response_status_code.is_some() || event.response_error_reason.is_some();
    if !is_main {
        return continue_request(page, request_id).await;
    }
    if !response_stage {
        let allowed = url::Url::parse(&event.request.url)
            .map(|url| url_in_hosts(guard.hosts, &url))
            .unwrap_or(false);
        if allowed {
            return continue_request(page, request_id).await;
        }
        {
            let mut shared = lock(shared);
            shared.blocked_url = Some(without_query(&event.request.url));
            shared.navigation_pending = false;
        }
        return fail_request(page, request_id, ErrorReason::BlockedByClient).await;
    }
    let Some(status) = event.response_status_code else {
        // The response failed (an error reason instead of a status).
        lock(shared).navigation_pending = false;
        return continue_request(page, request_id).await;
    };
    let status = u16::try_from(status).unwrap_or(0);
    let headers = event.response_headers.as_deref().unwrap_or(&[]);
    let content_type = header(headers, "content-type").unwrap_or_default();
    let disposition = header(headers, "content-disposition");
    let capture =
        guard.capture_files && is_file_response(status, &content_type, disposition.as_deref());
    {
        let mut shared = lock(shared);
        shared.http_status = Some(status);
        // A redirect leads to another request of the same navigation, and a
        // file being read is finished only once it is stored below.
        if !capture && !(300..400).contains(&status) {
            shared.navigation_pending = false;
        }
    }
    if !capture {
        return continue_request(page, request_id).await;
    }

    let declared = header(headers, "content-length").and_then(|value| value.parse::<usize>().ok());
    let read = match declared {
        Some(length) if length > guard.max_file_bytes => Err(too_large(guard.max_file_bytes)),
        _ => read_body(page, &request_id, guard.max_file_bytes).await,
    };
    {
        let mut shared = lock(shared);
        shared.file = Some(read.map(|bytes| CapturedFile {
            url: event.request.url.clone(),
            http_status: status,
            content_type,
            content_disposition: disposition,
            bytes,
        }));
        shared.navigation_pending = false;
    }
    // The body has been taken (or is not wanted); stop the navigation so the
    // browser neither renders nor downloads it.
    fail_request(page, request_id, ErrorReason::Aborted).await
}

/// A response is a file when the server says so, or when a successful
/// response is not an HTML document.
pub(crate) fn is_file_response(status: u16, content_type: &str, disposition: Option<&str>) -> bool {
    if !(200..300).contains(&status) {
        return false;
    }
    if disposition.is_some_and(|value| value.to_ascii_lowercase().contains("attachment")) {
        return true;
    }
    let media = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    !media.is_empty() && media != "text/html" && media != "application/xhtml+xml"
}

async fn read_body(
    page: &Page,
    request_id: &chromiumoxide::cdp::browser_protocol::fetch::RequestId,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let stream = page
        .execute(TakeResponseBodyAsStreamParams::new(request_id.clone()))
        .await
        .map_err(|error| ImauthError::Browser(format!("reading the file failed: {error}")))?
        .result
        .stream;
    let mut bytes = Vec::new();
    let result = loop {
        let chunk = match page
            .execute(ReadParams {
                handle: stream.clone(),
                offset: None,
                size: Some(READ_CHUNK_BYTES),
            })
            .await
        {
            Ok(response) => response.result,
            Err(error) => {
                break Err(ImauthError::Browser(format!(
                    "reading the file failed: {error}"
                )))
            }
        };
        let data = if chunk.base64_encoded.unwrap_or(false) {
            match base64::engine::general_purpose::STANDARD.decode(chunk.data.as_bytes()) {
                Ok(data) => data,
                Err(error) => break Err(ImauthError::Browser(format!("bad file chunk: {error}"))),
            }
        } else {
            chunk.data.into_bytes()
        };
        if bytes.len() + data.len() > max_bytes {
            break Err(too_large(max_bytes));
        }
        bytes.extend_from_slice(&data);
        if chunk.eof {
            break Ok(bytes);
        }
    };
    let _ = page.execute(CloseParams::new(stream)).await;
    result
}

fn too_large(max_bytes: usize) -> ImauthError {
    ImauthError::TooLarge(format!("the file is larger than {max_bytes} bytes"))
}

fn header(headers: &[HeaderEntry], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(name))
        .map(|entry| entry.value.clone())
}

pub(crate) fn without_query(url: &str) -> String {
    url.split(['?', '#']).next().unwrap_or("").to_string()
}

async fn continue_request(
    page: &Page,
    request_id: chromiumoxide::cdp::browser_protocol::fetch::RequestId,
) -> Result<()> {
    page.execute(ContinueRequestParams::new(request_id))
        .await
        .map(|_| ())
        .map_err(|error| ImauthError::Browser(format!("continue request failed: {error}")))
}

async fn fail_request(
    page: &Page,
    request_id: chromiumoxide::cdp::browser_protocol::fetch::RequestId,
    reason: ErrorReason,
) -> Result<()> {
    page.execute(FailRequestParams::new(request_id, reason))
        .await
        .map(|_| ())
        .map_err(|error| ImauthError::Browser(format!("fail request failed: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachments_and_non_html_bodies_are_files() {
        assert!(is_file_response(
            200,
            "application/octet-stream",
            Some("attachment; filename=\"a.zip\"")
        ));
        assert!(is_file_response(200, "text/html", Some("Attachment")));
        assert!(is_file_response(200, "application/zip", None));
        assert!(is_file_response(200, "text/plain; charset=utf-8", None));
    }

    #[test]
    fn pages_errors_and_redirects_are_not_files() {
        assert!(!is_file_response(200, "text/html; charset=utf-8", None));
        assert!(!is_file_response(200, "application/xhtml+xml", None));
        assert!(!is_file_response(200, "", None));
        assert!(!is_file_response(
            403,
            "application/zip",
            Some("attachment")
        ));
        assert!(!is_file_response(302, "application/zip", None));
    }

    #[test]
    fn blocked_urls_are_reported_without_their_query() {
        assert_eq!(
            without_query("https://evil.test/path?token=secret#x"),
            "https://evil.test/path"
        );
    }
}
