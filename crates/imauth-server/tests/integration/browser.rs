use imauth_proto::generated::v1::{
    browser_service_client::BrowserServiceClient, FetchAttachmentRequest, FetchPageRequest,
    Platform,
};

use super::support::{start_test_server, test_context, with_key};

const POST: &str = "https://cineaste.co.kr/bbs/board.php?bo_table=psd_caption&wr_id=1";

#[tokio::test]
async fn urls_outside_the_platform_are_refused_before_any_browser_work() {
    let context = test_context().await;
    let server = start_test_server(&context, Some("test-api-key".to_string())).await;
    let mut client = BrowserServiceClient::connect(server.endpoint.clone())
        .await
        .unwrap();

    for (platform, url) in [
        (Platform::Cineaste, "https://evil.test/"),
        (Platform::Cineaste, "http://cineaste.co.kr/"),
        (Platform::Naver, POST),
    ] {
        let error = client
            .fetch_page(with_key(FetchPageRequest {
                platform: platform as i32,
                url: url.into(),
            }))
            .await
            .unwrap_err();
        assert_eq!(error.code(), tonic::Code::InvalidArgument, "{url}");
    }
    let error = client
        .fetch_page(with_key(FetchPageRequest {
            platform: Platform::Instagram as i32,
            url: "https://www.instagram.com/".into(),
        }))
        .await
        .unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
    let error = client
        .fetch_attachment(with_key(FetchAttachmentRequest {
            platform: Platform::Cineaste as i32,
            url: "https://cineaste.co.kr/bbs/download.php?no=0".into(),
            referer_url: "https://evil.test/".into(),
        }))
        .await
        .unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
}

#[tokio::test]
async fn fetches_require_the_api_key() {
    let context = test_context().await;
    let server = start_test_server(&context, Some("test-api-key".to_string())).await;
    let mut client = BrowserServiceClient::connect(server.endpoint.clone())
        .await
        .unwrap();

    let error = client
        .fetch_page(tonic::Request::new(FetchPageRequest {
            platform: Platform::Cineaste as i32,
            url: POST.into(),
        }))
        .await
        .unwrap_err();

    assert_eq!(error.code(), tonic::Code::Unauthenticated);
}

#[tokio::test]
async fn a_browser_failure_ends_the_stream_with_an_error() {
    let context = test_context().await;
    let server = start_test_server(&context, Some("test-api-key".to_string())).await;
    let mut client = BrowserServiceClient::connect(server.endpoint.clone())
        .await
        .unwrap();

    let mut stream = client
        .fetch_page(with_key(FetchPageRequest {
            platform: Platform::Cineaste as i32,
            url: POST.into(),
        }))
        .await
        .unwrap()
        .into_inner();

    let error = stream.message().await.unwrap_err();
    assert_eq!(error.code(), tonic::Code::Internal);
}
