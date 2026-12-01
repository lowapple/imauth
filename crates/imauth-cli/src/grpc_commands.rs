use crate::cli_support::{
    connect_channel, platform_to_proto, resolve_password, with_api_key, Commands, CredentialAction,
};
use imauth_proto::generated::v1::{
    auth_service_client::AuthServiceClient, browser_service_client::BrowserServiceClient,
    credential_service_client::CredentialServiceClient,
    session_service_client::SessionServiceClient, AuthStatus, CancelRequest,
    DeleteCredentialRequest, Empty, ExportRequest, FetchAttachmentRequest, FetchAttachmentResponse,
    FetchPageRequest, FetchPageResponse, FetchStatus, GetCookiesRequest, GetCredentialRequest,
    LoginRequest, SaveCredentialRequest, StatusRequest, ValidateRequest, ValidationResult,
};

/// Attachments are capped at 20 MiB on the server; leave room for the rest of
/// the message.
const MAX_FETCH_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
use std::io::{self, Write};
use std::path::PathBuf;

pub(crate) async fn run(
    command: Commands,
    server: String,
    api_key: Option<String>,
    tls_ca: Option<PathBuf>,
    tls_domain: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let channel = connect_channel(&server, tls_ca.as_deref(), tls_domain.as_deref()).await?;
    match command {
        Commands::Login { platform } => {
            let mut client = AuthServiceClient::new(channel);
            let request = with_api_key(
                tonic::Request::new(LoginRequest {
                    platform: platform_to_proto(&platform)?,
                }),
                &api_key,
            )?;
            let mut stream = client.login(request).await?.into_inner();
            while let Some(event) = stream.message().await? {
                let status = AuthStatus::try_from(event.status).unwrap_or(AuthStatus::Unspecified);
                println!("Status: {}", status.as_str_name());
                println!("Message: {}", event.message);
                if !event.viewer_url.is_empty() {
                    println!();
                    println!("Open this URL in your browser to log in:");
                    println!("  {}", event.viewer_url);
                    println!();
                    print!("Waiting for login... ");
                    io::stdout().flush()?;
                }
                match status {
                    AuthStatus::Connected => {
                        println!("Login successful! Cookies: {}", event.cookies.len());
                        break;
                    }
                    AuthStatus::Failed => {
                        println!("Login failed: {}", event.message);
                        break;
                    }
                    _ => {}
                }
            }
        }
        Commands::Status { session_id } => {
            let mut client = AuthServiceClient::new(channel);
            let response = client
                .get_status(with_api_key(
                    tonic::Request::new(StatusRequest { session_id }),
                    &api_key,
                )?)
                .await?;
            println!("{:#?}", response.into_inner());
        }
        Commands::Cancel { session_id } => {
            let mut client = AuthServiceClient::new(channel);
            let response = client
                .cancel(with_api_key(
                    tonic::Request::new(CancelRequest { session_id }),
                    &api_key,
                )?)
                .await?
                .into_inner();
            println!("{}", response.message);
        }
        Commands::Validate { platform } => {
            let mut client = SessionServiceClient::new(channel);
            let response = client
                .validate_session(with_api_key(
                    tonic::Request::new(ValidateRequest {
                        platform: platform_to_proto(&platform)?,
                    }),
                    &api_key,
                )?)
                .await?
                .into_inner();
            print!("{}", format_validation(&response));
        }
        Commands::Connections => {
            let mut client = SessionServiceClient::new(channel);
            let response = client
                .get_connection_status(with_api_key(tonic::Request::new(Empty {}), &api_key)?)
                .await?
                .into_inner();
            let mut platforms: Vec<_> = response.platforms.into_iter().collect();
            platforms.sort_by(|left, right| left.0.cmp(&right.0));
            for (platform, connected) in platforms {
                println!("{platform}: {connected}");
            }
        }
        Commands::Cookies { platform, format } => {
            let mut client = SessionServiceClient::new(channel);
            if format == "netscape" {
                let response = client
                    .export_netscape(with_api_key(
                        tonic::Request::new(ExportRequest {
                            platform: platform_to_proto(&platform)?,
                        }),
                        &api_key,
                    )?)
                    .await?;
                println!("{}", response.into_inner().content);
            } else {
                let response = client
                    .get_cookies(with_api_key(
                        tonic::Request::new(GetCookiesRequest {
                            platform: platform_to_proto(&platform)?,
                            domains: vec![],
                        }),
                        &api_key,
                    )?)
                    .await?;
                for cookie in response.into_inner().cookies {
                    println!(
                        "{}={} (domain: {}, path: {})",
                        cookie.name, cookie.value, cookie.domain, cookie.path
                    );
                }
            }
        }
        Commands::Credentials { action } => {
            let mut client = CredentialServiceClient::new(channel);
            match action {
                CredentialAction::Save {
                    platform,
                    username,
                    password,
                    password_stdin,
                    twofa_method,
                } => {
                    let password = resolve_password(password, password_stdin)?;
                    let response = client
                        .save(with_api_key(
                            tonic::Request::new(SaveCredentialRequest {
                                platform: platform_to_proto(&platform)?,
                                username,
                                password,
                                twofa_method: twofa_method.unwrap_or_default(),
                            }),
                            &api_key,
                        )?)
                        .await?;
                    println!("{:#?}", response.into_inner());
                }
                CredentialAction::Get { platform } => {
                    let response = client
                        .get(with_api_key(
                            tonic::Request::new(GetCredentialRequest {
                                platform: platform_to_proto(&platform)?,
                            }),
                            &api_key,
                        )?)
                        .await?;
                    println!("{:#?}", response.into_inner());
                }
                CredentialAction::Delete { platform } => {
                    let response = client
                        .delete(with_api_key(
                            tonic::Request::new(DeleteCredentialRequest {
                                platform: platform_to_proto(&platform)?,
                            }),
                            &api_key,
                        )?)
                        .await?;
                    println!("{:#?}", response.into_inner());
                }
            }
        }
        Commands::FetchPage { platform, url, out } => {
            let mut client = BrowserServiceClient::new(channel)
                .max_decoding_message_size(MAX_FETCH_MESSAGE_BYTES);
            let request = with_api_key(
                tonic::Request::new(FetchPageRequest {
                    platform: platform_to_proto(&platform)?,
                    url,
                }),
                &api_key,
            )?;
            let mut stream = client.fetch_page(request).await?.into_inner();
            let page = completed(&mut stream).await?;
            eprintln!(
                "{} (HTTP {}) {}",
                page.title, page.http_status, page.final_url
            );
            match out {
                Some(path) => std::fs::write(&path, page.html.as_bytes())?,
                None => println!("{}", page.html),
            }
        }
        Commands::FetchAttachment {
            platform,
            url,
            referer,
            out_dir,
        } => {
            let mut client = BrowserServiceClient::new(channel)
                .max_decoding_message_size(MAX_FETCH_MESSAGE_BYTES);
            let request = with_api_key(
                tonic::Request::new(FetchAttachmentRequest {
                    platform: platform_to_proto(&platform)?,
                    url,
                    referer_url: referer.unwrap_or_default(),
                }),
                &api_key,
            )?;
            let mut stream = client.fetch_attachment(request).await?.into_inner();
            let file = completed(&mut stream).await?;
            let path = out_dir.join(local_file_name(&file.file_name)?);
            std::fs::write(&path, &file.content)?;
            println!(
                "{} ({} bytes, {})",
                path.display(),
                file.content.len(),
                file.content_type
            );
        }
        Commands::Provider { .. } => return Err("Provider commands must run locally".into()),
    }
    Ok(())
}

/// The last path component of a server-chosen file name, so a name such as
/// `../x` or `/etc/x` cannot leave the output directory.
fn local_file_name(name: &str) -> Result<&std::ffi::OsStr, Box<dyn std::error::Error>> {
    std::path::Path::new(name)
        .file_name()
        .filter(|base| *base != "." && *base != "..")
        .ok_or_else(|| format!("the server sent an unusable file name: {name:?}").into())
}

/// The progress fields both fetch responses share.
trait FetchProgress {
    fn parts(&self) -> (i32, &str, &str);
}

impl FetchProgress for FetchPageResponse {
    fn parts(&self) -> (i32, &str, &str) {
        (self.status, &self.message, &self.viewer_url)
    }
}

impl FetchProgress for FetchAttachmentResponse {
    fn parts(&self) -> (i32, &str, &str) {
        (self.status, &self.message, &self.viewer_url)
    }
}

/// Reads fetch events until the result, telling the user when a bot check
/// waits for them in the viewer.
async fn completed<T: FetchProgress>(
    stream: &mut tonic::Streaming<T>,
) -> Result<T, Box<dyn std::error::Error>> {
    while let Some(event) = stream.message().await? {
        let (status, message, viewer_url) = event.parts();
        match FetchStatus::try_from(status).unwrap_or(FetchStatus::Unspecified) {
            FetchStatus::Completed => return Ok(event),
            FetchStatus::ChallengeRequired => {
                eprintln!("{message}:");
                eprintln!("  {viewer_url}");
            }
            _ => eprintln!("{message}"),
        }
    }
    Err("the fetch ended without a result".into())
}

/// `Verified` tells whether the provider itself answered; when false, `Valid`
/// only reflects the stored session cookie.
fn format_validation(result: &ValidationResult) -> String {
    format!(
        "Valid: {}\nVerified by provider: {}\nSession cookie: {}\nExpires at: {}\n",
        result.valid, result.verified, result.session_cookie_name, result.expires_at
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_file_names_stay_inside_the_output_directory() {
        assert_eq!(local_file_name("sub.zip").unwrap(), "sub.zip");
        assert_eq!(local_file_name("../escape.zip").unwrap(), "escape.zip");
        assert_eq!(local_file_name("/etc/passwd").unwrap(), "passwd");
        assert!(local_file_name("..").is_err());
        assert!(local_file_name("").is_err());
    }

    #[test]
    fn validation_output_shows_whether_the_provider_answered() {
        let result = ValidationResult {
            valid: true,
            expires_at: 1_830_646_536,
            session_cookie_name: "TOKEN".into(),
            verified: false,
        };
        assert_eq!(
            format_validation(&result),
            "Valid: true\nVerified by provider: false\nSession cookie: TOKEN\nExpires at: 1830646536\n"
        );
    }
}
