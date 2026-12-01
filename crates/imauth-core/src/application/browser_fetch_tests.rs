use super::*;
use crate::ports::browser::{FetchGuard, PageState};
use std::sync::Mutex as StdMutex;

type Hook = Box<dyn FnMut(&mut World) + Send>;
type NavigateHook = Box<dyn FnMut(&mut World, &str) + Send>;

/// A scripted page. Hooks change the world when the use case acts on it.
#[derive(Default)]
struct World {
    url: String,
    title: String,
    ready: bool,
    http_status: Option<u16>,
    blocked: Option<String>,
    dialog: Option<String>,
    navigation_pending: bool,
    navigation_error: Option<String>,
    account: Option<String>,
    html: String,
    challenge: Option<String>,
    file: Option<Result<CapturedFile>>,
    guard: Option<FetchGuard>,
    navigations: Vec<(String, Option<String>)>,
    clicks: u32,
    submits: u32,
    polls: u32,
    on_navigate: Option<NavigateHook>,
    on_click: Option<Hook>,
    on_submit: Option<Hook>,
    on_poll: Option<Hook>,
}

type Shared = Arc<StdMutex<World>>;

fn world() -> Shared {
    Arc::new(StdMutex::new(World::default()))
}

fn show_page(world: &mut World, url: &str, title: &str) {
    world.url = url.into();
    world.title = title.into();
    world.ready = true;
    world.http_status = Some(200);
    world.html = format!("<html><title>{title}</title></html>");
    world.challenge = None;
}

const TURNSTILE: &str = r#"{"kind":"turnstile","solved":false,"puzzle":false,"x":10,"y":20}"#;
const RECAPTCHA: &str = r#"{"kind":"recaptcha","solved":false,"puzzle":false,"x":30,"y":40}"#;
const RECAPTCHA_SOLVED: &str = r#"{"kind":"recaptcha","solved":true,"puzzle":false,"x":30,"y":40}"#;
const RECAPTCHA_PUZZLE: &str = r#"{"kind":"recaptcha","solved":false,"puzzle":true,"x":30,"y":40}"#;

const ACCOUNT_COOKIE: &str = "6e1280981e1dfd9169c5dea9c28ff2e3";

fn cineaste_cookie(name: &str, value: &str) -> Cookie {
    Cookie {
        name: name.into(),
        value: value.into(),
        domain: ".cineaste.co.kr".into(),
        path: "/".into(),
        expires: None,
        http_only: true,
        secure: true,
    }
}

struct FakePage(Shared);

#[async_trait]
impl PageDriver for FakePage {
    async fn navigate(&self, _url: &str, _timeout_secs: u64) -> Result<()> {
        unreachable!()
    }
    async fn get_cookies(&self) -> Result<Vec<Cookie>> {
        let account = self.0.lock().unwrap().account.clone();
        let mut cookies = account
            .map(|value| vec![cineaste_cookie(ACCOUNT_COOKIE, &value)])
            .unwrap_or_default();
        cookies.extend(vec![
            Cookie {
                name: "PHPSESSID".into(),
                value: "v".into(),
                domain: ".cineaste.co.kr".into(),
                path: "/".into(),
                expires: None,
                http_only: true,
                secure: true,
            },
            Cookie {
                name: "other".into(),
                value: "v".into(),
                domain: ".example.com".into(),
                path: "/".into(),
                expires: None,
                http_only: false,
                secure: false,
            },
        ]);
        Ok(cookies)
    }
    async fn screenshot(&self) -> Result<Vec<u8>> {
        unreachable!()
    }
    async fn content_html(&self) -> Result<String> {
        Ok(self.0.lock().unwrap().html.clone())
    }
    async fn run_script(&self, _expression: &str) -> Result<()> {
        unreachable!()
    }
    async fn close(&self) -> Result<()> {
        Ok(())
    }
    async fn guard(&self, guard: FetchGuard) -> Result<()> {
        self.0.lock().unwrap().guard = Some(guard);
        Ok(())
    }
    async fn start_navigation(&self, url: &str, referrer: Option<String>) -> Result<()> {
        let mut world = self.0.lock().unwrap();
        world.navigations.push((url.to_string(), referrer));
        if let Some(mut hook) = world.on_navigate.take() {
            hook(&mut world, url);
            world.on_navigate = Some(hook);
        }
        Ok(())
    }
    async fn state(&self) -> Result<PageState> {
        let mut world = self.0.lock().unwrap();
        world.polls += 1;
        if let Some(mut hook) = world.on_poll.take() {
            hook(&mut world);
            world.on_poll = Some(hook);
        }
        Ok(PageState {
            url: world.url.clone(),
            title: world.title.clone(),
            ready: world.ready,
            http_status: world.http_status,
            blocked_url: world.blocked.clone(),
            dialog: world.dialog.clone(),
            navigation_pending: world.navigation_pending,
            navigation_error: world.navigation_error.clone(),
        })
    }
    async fn take_file(&self) -> Result<Option<CapturedFile>> {
        self.0.lock().unwrap().file.take().transpose()
    }
    async fn evaluate_json(&self, expression: &str) -> Result<String> {
        let mut world = self.0.lock().unwrap();
        if expression == CHALLENGE_SCRIPT {
            return Ok(world.challenge.clone().unwrap_or_else(|| "null".into()));
        }
        assert_eq!(expression, SUBMIT_CHALLENGE_SCRIPT);
        world.submits += 1;
        if let Some(mut hook) = world.on_submit.take() {
            hook(&mut world);
            world.on_submit = Some(hook);
        }
        Ok("true".into())
    }
    async fn click_at(&self, _x: f64, _y: f64) -> Result<()> {
        let mut world = self.0.lock().unwrap();
        world.clicks += 1;
        if let Some(mut hook) = world.on_click.take() {
            hook(&mut world);
            world.on_click = Some(hook);
        }
        Ok(())
    }
}

struct FakeSession(Shared, Arc<StdMutex<u32>>);

#[async_trait]
impl BrowserSession for FakeSession {
    async fn new_page(&mut self) -> Result<Box<dyn PageDriver>> {
        Ok(Box::new(FakePage(self.0.clone())))
    }
    async fn reconnect(&mut self) -> Result<Box<dyn PageDriver>> {
        unreachable!()
    }
    async fn wait_disconnected(&self) {}
    async fn close(&mut self) -> Result<()> {
        *self.1.lock().unwrap() += 1;
        Ok(())
    }
    async fn existing_pages(&self) -> Result<Vec<Box<dyn PageDriver>>> {
        Ok(vec![])
    }
    fn viewer_url(&self) -> String {
        "https://viewer.test/index.html".into()
    }
}

struct FakeFactory {
    world: Shared,
    closed: Arc<StdMutex<u32>>,
    acquired: Arc<StdMutex<Vec<Instant>>>,
}

#[async_trait]
impl BrowserSessionFactory for FakeFactory {
    async fn acquire(&self) -> Result<Box<dyn BrowserSession>> {
        self.acquired.lock().unwrap().push(Instant::now());
        Ok(Box::new(FakeSession(
            self.world.clone(),
            self.closed.clone(),
        )))
    }
    fn viewer_url(&self) -> Option<String> {
        None
    }
}

struct Harness {
    world: Shared,
    closed: Arc<StdMutex<u32>>,
    acquired: Arc<StdMutex<Vec<Instant>>>,
    fetch: Arc<BrowserFetchUseCase>,
}

fn harness(limits: FetchLimits) -> Harness {
    let world = world();
    let closed = Arc::new(StdMutex::new(0));
    let acquired = Arc::new(StdMutex::new(Vec::new()));
    let factory = FakeFactory {
        world: world.clone(),
        closed: closed.clone(),
        acquired: acquired.clone(),
    };
    Harness {
        world,
        closed,
        acquired,
        fetch: Arc::new(BrowserFetchUseCase::new(Arc::new(factory), limits)),
    }
}

const POST: &str = "https://cineaste.co.kr/bbs/board.php?bo_table=psd_caption&wr_id=1";
const DOWNLOAD: &str = "https://cineaste.co.kr/bbs/download.php?bo_table=psd_caption&wr_id=1&no=0";

fn zip(url: &str) -> CapturedFile {
    CapturedFile {
        url: url.into(),
        http_status: 200,
        content_type: "application/octet-stream".into(),
        content_disposition: Some("attachment; filename=\"sub.zip\"".into()),
        bytes: b"PK\x03\x04".to_vec(),
    }
}

fn channel() -> (mpsc::Sender<FetchEvent>, mpsc::Receiver<FetchEvent>) {
    mpsc::channel(8)
}

fn drain(rx: &mut mpsc::Receiver<FetchEvent>) -> Vec<FetchEvent> {
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event);
    }
    events
}

#[test]
fn only_https_urls_on_the_platform_hosts_are_accepted() {
    assert!(BrowserFetchUseCase::check_url(Platform::Cineaste, POST).is_ok());
    assert!(BrowserFetchUseCase::check_url(
        Platform::Naver,
        "https://download.blog.naver.com/open/a/b.zip"
    )
    .is_ok());
    for (platform, url) in [
        (Platform::Cineaste, "http://cineaste.co.kr/"),
        (Platform::Cineaste, "https://cineaste.co.kr:8443/"),
        (Platform::Cineaste, "https://evil.cineaste.co.kr/"),
        (Platform::Cineaste, "https://cineaste.co.kr.evil.test/"),
        (Platform::Cineaste, "https://user@cineaste.co.kr/"),
        (Platform::Cineaste, "https://blog.naver.com/x"),
        (Platform::Naver, "https://nid.naver.com/nidlogin.login"),
        (Platform::Naver, "file:///etc/passwd"),
        (Platform::Naver, "not a url"),
    ] {
        assert!(
            matches!(
                BrowserFetchUseCase::check_url(platform, url),
                Err(ImauthError::NotAllowed(_))
            ),
            "{platform:?} {url}"
        );
    }
    assert!(matches!(
        BrowserFetchUseCase::check_url(Platform::Instagram, "https://www.instagram.com/"),
        Err(ImauthError::Platform(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn a_page_without_a_bot_check_returns_its_html_and_platform_cookies() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| show_page(w, url, "post")));
    let (tx, mut rx) = channel();

    let page = h
        .fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap();

    assert_eq!(page.final_url, POST);
    assert_eq!(page.http_status, 200);
    assert_eq!(page.title, "post");
    assert!(page.html.contains("<title>post</title>"));
    assert_eq!(page.cookies.len(), 1);
    assert_eq!(drain(&mut rx), vec![FetchEvent::Loading]);
    let world = h.world.lock().unwrap();
    let guard = world.guard.unwrap();
    assert!(!guard.capture_files);
    assert_eq!(guard.hosts, Platform::Cineaste.browser_fetch_hosts());
    assert_eq!(world.clicks, 0);
    assert_eq!(*h.closed.lock().unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn turnstile_is_clicked_and_the_page_continues() {
    let h = harness(FetchLimits::default());
    {
        let mut w = h.world.lock().unwrap();
        w.on_navigate = Some(Box::new(|w, url| {
            show_page(w, url, "봇 검사 중입니다");
            w.http_status = Some(403);
            w.challenge = Some(TURNSTILE.into());
        }));
        w.on_click = Some(Box::new(|w| {
            let url = w.url.clone();
            show_page(w, &url, "post");
        }));
    }
    let (tx, mut rx) = channel();

    let page = h
        .fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap();

    assert_eq!(page.title, "post");
    assert_eq!(page.http_status, 200);
    assert_eq!(h.world.lock().unwrap().clicks, 1);
    assert_eq!(drain(&mut rx), vec![FetchEvent::Loading]);
}

#[tokio::test(start_paused = true)]
async fn two_failed_clicks_hand_the_check_to_the_viewer_and_wait_for_the_user() {
    let h = harness(FetchLimits::default());
    {
        let mut w = h.world.lock().unwrap();
        w.on_navigate = Some(Box::new(|w, url| {
            show_page(w, url, "봇 검사 중입니다");
            w.challenge = Some(TURNSTILE.into());
        }));
        // The user passes the check in the viewer some polls after being asked.
        w.on_poll = Some(Box::new(|w| {
            if w.clicks == 2 && w.polls > 60 {
                let url = w.url.clone();
                show_page(w, &url, "post");
            }
        }));
    }
    let (tx, mut rx) = channel();

    let page = h
        .fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap();

    assert_eq!(page.title, "post");
    assert_eq!(h.world.lock().unwrap().clicks, 2);
    assert_eq!(
        drain(&mut rx),
        vec![
            FetchEvent::Loading,
            FetchEvent::ChallengeRequired {
                viewer_url: "https://viewer.test/index.html".into()
            }
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_check_times_out_after_the_challenge_budget() {
    let h = harness(FetchLimits {
        challenge_timeout: Duration::from_secs(20),
        ..FetchLimits::default()
    });
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| {
        show_page(w, url, "봇 검사 중입니다");
        w.challenge = Some(TURNSTILE.into());
    }));
    let (tx, _rx) = channel();

    let error = h
        .fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap_err();

    assert!(matches!(error, ImauthError::Timeout(message) if message.contains("viewer")));
    assert_eq!(*h.closed.lock().unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn unattended_fetch_fails_instead_of_asking() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| {
        show_page(w, url, "봇 검사 중입니다");
        w.challenge = Some(TURNSTILE.into());
    }));

    let error = h
        .fetch
        .fetch_page_unattended(Platform::Cineaste, "https://cineaste.co.kr/")
        .await
        .unwrap_err();

    assert!(matches!(error, ImauthError::FetchFailed(_)));
    assert_eq!(h.world.lock().unwrap().clicks, 2);
}

#[tokio::test(start_paused = true)]
async fn an_image_puzzle_is_never_clicked() {
    let h = harness(FetchLimits::default());
    {
        let mut w = h.world.lock().unwrap();
        w.on_navigate = Some(Box::new(|w, url| {
            show_page(w, url, "자동수집방지");
            w.challenge = Some(RECAPTCHA_PUZZLE.into());
        }));
        w.on_poll = Some(Box::new(|w| {
            if w.polls > 10 {
                w.challenge = Some(RECAPTCHA_SOLVED.into());
            }
        }));
        w.on_submit = Some(Box::new(|w| {
            let url = w.url.clone();
            w.file = Some(Ok(zip(&url)));
        }));
    }
    let (tx, mut rx) = channel();

    let file = h
        .fetch
        .fetch_attachment(Platform::Cineaste, DOWNLOAD, None, &tx)
        .await
        .unwrap();

    assert_eq!(file.file_name, "sub.zip");
    let world = h.world.lock().unwrap();
    assert_eq!(world.clicks, 0);
    assert_eq!(world.submits, 1);
    assert!(matches!(
        drain(&mut rx).as_slice(),
        [FetchEvent::Loading, FetchEvent::ChallengeRequired { .. }]
    ));
}

#[tokio::test(start_paused = true)]
async fn attachment_opens_the_referer_then_passes_recaptcha_and_returns_the_file() {
    let h = harness(FetchLimits::default());
    {
        let mut w = h.world.lock().unwrap();
        w.on_navigate = Some(Box::new(|w, url| {
            if url == POST {
                show_page(w, url, "post");
            } else {
                show_page(w, url, "자동수집방지");
                w.challenge = Some(RECAPTCHA.into());
            }
        }));
        w.on_click = Some(Box::new(|w| w.challenge = Some(RECAPTCHA_SOLVED.into())));
        w.on_submit = Some(Box::new(|w| {
            let url = w.url.clone();
            w.file = Some(Ok(zip(&url)));
        }));
    }
    let (tx, _rx) = channel();

    let file = h
        .fetch
        .fetch_attachment(Platform::Cineaste, DOWNLOAD, Some(POST), &tx)
        .await
        .unwrap();

    assert_eq!(file.file_name, "sub.zip");
    assert_eq!(file.bytes, b"PK\x03\x04");
    assert_eq!(file.final_url, DOWNLOAD);
    let world = h.world.lock().unwrap();
    assert!(world.guard.unwrap().capture_files);
    assert_eq!(
        world.navigations,
        vec![
            (POST.to_string(), None),
            (DOWNLOAD.to_string(), Some(POST.to_string()))
        ]
    );
    assert_eq!((world.clicks, world.submits), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn a_direct_file_link_needs_no_page() {
    let h = harness(FetchLimits::default());
    let url = "https://download.blog.naver.com/open/abc/NANA%EF%BC%8DS1%EF%BC%8DBD.zip";
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| {
        w.url = "about:blank".into();
        w.ready = true;
        w.file = Some(Ok(CapturedFile {
            content_disposition: Some(
                "attachment; filename*=UTF-8''NANA%EF%BC%8DS1%EF%BC%8DBD.zip".into(),
            ),
            ..zip(url)
        }));
    }));
    let (tx, _rx) = channel();

    let file = h
        .fetch
        .fetch_attachment(Platform::Naver, url, None, &tx)
        .await
        .unwrap();

    assert_eq!(file.file_name, "NANA－S1－BD.zip");
}

#[tokio::test(start_paused = true)]
async fn a_page_instead_of_a_file_fails_with_what_the_site_said() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| {
        show_page(w, url, "씨네스트");
        w.dialog = Some("포인트가 부족합니다.".into());
    }));
    let (tx, _rx) = channel();

    let error = h
        .fetch
        .fetch_attachment(Platform::Cineaste, DOWNLOAD, None, &tx)
        .await
        .unwrap_err();

    assert!(
        matches!(&error, ImauthError::FetchFailed(message) if message.contains("포인트가 부족합니다") && !message.contains("wr_id")),
        "{error}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_referer_that_answers_with_a_file_fails_instead_of_waiting() {
    let h = harness(FetchLimits::default());
    {
        // The referer is itself a download link: the guard reads it as a file
        // and no page is ever shown for it.
        let mut w = h.world.lock().unwrap();
        w.on_navigate = Some(Box::new(|w, url| {
            w.file = Some(Ok(zip(url)));
        }));
    }
    let (tx, _rx) = channel();

    let error = h
        .fetch
        .fetch_attachment(Platform::Cineaste, DOWNLOAD, Some(POST), &tx)
        .await
        .unwrap_err();

    assert!(
        matches!(&error, ImauthError::FetchFailed(message)
            if message.contains("file, not a page")
                && message.contains("bbs/board.php")
                && !message.contains("wr_id")),
        "{error}"
    );
    // The attachment URL itself was never opened.
    assert_eq!(h.world.lock().unwrap().navigations.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_oversized_file_is_reported() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, _url| {
        w.file = Some(Err(ImauthError::TooLarge("big".into())));
    }));
    let (tx, _rx) = channel();

    let error = h
        .fetch
        .fetch_attachment(Platform::Cineaste, DOWNLOAD, None, &tx)
        .await
        .unwrap_err();

    assert!(matches!(error, ImauthError::TooLarge(_)));
}

#[tokio::test(start_paused = true)]
async fn a_navigation_outside_the_platform_fails() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| {
        show_page(w, url, "post");
        w.blocked = Some("https://evil.test/landing".into());
    }));
    let (tx, _rx) = channel();

    let error = h
        .fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap_err();

    assert!(matches!(error, ImauthError::NotAllowed(message) if message.contains("evil.test")));
}

#[tokio::test(start_paused = true)]
async fn an_oversized_page_is_reported() {
    let h = harness(FetchLimits {
        max_page_bytes: 10,
        ..FetchLimits::default()
    });
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| show_page(w, url, "post")));
    let (tx, _rx) = channel();

    let error = h
        .fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap_err();

    assert!(matches!(error, ImauthError::TooLarge(_)));
}

#[tokio::test(start_paused = true)]
async fn fetches_run_one_at_a_time_with_a_pause_after_each() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| show_page(w, url, "post")));
    let (tx, _rx) = channel();
    let (tx2, _rx2) = channel();

    let first = h.fetch.clone();
    let second = h.fetch.clone();
    let (a, b) = tokio::join!(
        async move {
            first
                .fetch_attachment(Platform::Cineaste, DOWNLOAD, None, &tx)
                .await
        },
        async move {
            tokio::time::sleep(Duration::from_millis(1)).await;
            second.fetch_page(Platform::Cineaste, POST, &tx2).await
        }
    );

    assert!(a.is_err(), "the download page has no file");
    assert!(b.is_ok());
    let acquired = h.acquired.lock().unwrap();
    assert_eq!(acquired.len(), 2);
    // The page fetch waited for the attachment fetch and its 15 s pause.
    assert!(acquired[1] - acquired[0] >= FetchLimits::default().file_interval);
}

#[tokio::test(start_paused = true)]
async fn too_many_waiting_fetches_are_refused() {
    let h = harness(FetchLimits {
        max_waiting: 0,
        ..FetchLimits::default()
    });
    {
        // The first fetch stays busy loading for a few polls.
        let mut w = h.world.lock().unwrap();
        w.on_navigate = Some(Box::new(|w, url| {
            show_page(w, url, "post");
            w.ready = false;
        }));
        w.on_poll = Some(Box::new(|w| w.ready = w.polls > 3));
    }
    let (tx, _rx) = channel();
    let (tx2, _rx2) = channel();

    let first = h.fetch.clone();
    let second = h.fetch.clone();
    let (a, b) = tokio::join!(
        async move { first.fetch_page(Platform::Cineaste, POST, &tx).await },
        async move { second.fetch_page(Platform::Cineaste, POST, &tx2).await }
    );

    assert!(a.is_ok());
    assert!(matches!(b, Err(ImauthError::Busy(_))));
}

#[tokio::test(start_paused = true)]
async fn the_browser_probe_reads_the_page_and_returns_platform_cookies() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| {
        show_page(w, url, "씨네스트");
        w.html = "<a href=\"https://cineaste.co.kr/bbs/logout.php\">로그아웃</a>".into();
    }));
    let probe = BrowserProbeClient::new(h.fetch.clone());

    h.world.lock().unwrap().account = Some("same".into());
    let stored = [cineaste_cookie(ACCOUNT_COOKIE, "same")];

    let answer = probe.get("https://cineaste.co.kr/", &stored).await.unwrap();

    assert_eq!(answer.status, 200);
    assert_eq!(
        Platform::Cineaste.session_probe().check.judge(&answer),
        crate::domain::SessionVerdict::SignedIn
    );
    // The account cookie and PHPSESSID; not the foreign-domain cookie.
    assert_eq!(answer.set_cookies.len(), 2);
    assert!(probe.get("https://example.com/", &[]).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn the_browser_probe_never_returns_another_accounts_cookies() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| show_page(w, url, "씨네스트")));
    let probe = BrowserProbeClient::new(h.fetch.clone());
    let stored = [cineaste_cookie(ACCOUNT_COOKIE, "stored-account")];

    h.world.lock().unwrap().account = Some("other-account".into());
    assert!(probe.get("https://cineaste.co.kr/", &stored).await.is_err());

    // Without an account cookie in the browser nothing is returned to save.
    h.world.lock().unwrap().account = None;
    let answer = probe.get("https://cineaste.co.kr/", &stored).await.unwrap();
    assert!(answer.set_cookies.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_slow_download_is_not_mistaken_for_the_referer_page() {
    let h = harness(FetchLimits::default());
    {
        let mut w = h.world.lock().unwrap();
        w.on_navigate = Some(Box::new(|w, url| {
            if url == POST {
                show_page(w, url, "post");
            } else {
                // The referer page stays on screen while the download waits.
                w.navigation_pending = true;
            }
        }));
        w.on_poll = Some(Box::new(|w| {
            if w.navigation_pending && w.polls > 40 {
                w.navigation_pending = false;
                w.file = Some(Ok(zip(DOWNLOAD)));
            }
        }));
    }
    let (tx, _rx) = channel();

    let file = h
        .fetch
        .fetch_attachment(Platform::Cineaste, DOWNLOAD, Some(POST), &tx)
        .await
        .unwrap();

    assert_eq!(file.file_name, "sub.zip");
}

#[tokio::test(start_paused = true)]
async fn a_failed_navigation_reports_its_error() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, _url| {
        w.ready = true;
        w.url = "about:blank".into();
        w.navigation_error = Some("net::ERR_NAME_NOT_RESOLVED".into());
    }));
    let (tx, _rx) = channel();

    let error = h
        .fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap_err();

    assert!(
        matches!(&error, ImauthError::FetchFailed(message) if message.contains("ERR_NAME_NOT_RESOLVED")),
        "{error}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_bot_check_result_is_not_taken_as_no_check() {
    let h = harness(FetchLimits {
        operation_timeout: Duration::from_secs(5),
        ..FetchLimits::default()
    });
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| {
        show_page(w, url, "봇 검사 중입니다");
        w.challenge = Some("not json".into());
    }));
    let (tx, _rx) = channel();

    let error = h
        .fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap_err();

    assert!(matches!(error, ImauthError::Timeout(_)));
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_fetch_still_delays_the_next_one() {
    let h = harness(FetchLimits::default());
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| {
        show_page(w, url, "post");
        w.ready = false;
    }));
    let (tx, _rx) = channel();

    // The first fetch never finishes loading and is cancelled.
    let cancelled = tokio::time::timeout(
        Duration::from_secs(1),
        h.fetch.fetch_page(Platform::Cineaste, POST, &tx),
    )
    .await;
    assert!(cancelled.is_err());
    let cancelled_at = Instant::now();
    h.world.lock().unwrap().on_navigate = Some(Box::new(|w, url| show_page(w, url, "post")));

    h.fetch
        .fetch_page(Platform::Cineaste, POST, &tx)
        .await
        .unwrap();

    let acquired = h.acquired.lock().unwrap();
    assert!(acquired[1] - cancelled_at >= FetchLimits::default().page_interval);
}
