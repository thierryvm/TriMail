//! OAuth 2.0 flows against the Microsoft identity platform (consumers tenant).
//!
//! Two sign-in flows are offered: authorization code with PKCE through a
//! loopback redirect (the default), and the device code flow for machines
//! without a usable browser. Both return a refresh token that the caller
//! stores in the system keyring. No token, code or e-mail address is ever
//! logged here, and every token-bearing type has a redacted `Debug`.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oauth2::basic::{
    BasicErrorResponse, BasicRevocationErrorResponse, BasicTokenIntrospectionResponse,
    BasicTokenType,
};
use oauth2::url::Url;
use oauth2::{
    AsyncHttpClient, AuthType, AuthUrl, Client, ClientId as OAuthClientId, CsrfToken,
    DeviceAuthorizationUrl, EndpointNotSet, EndpointSet, ErrorResponseType, ExtraTokenFields,
    HttpRequest, HttpResponse, PkceCodeChallenge, RedirectUrl, RefreshToken, RequestTokenError,
    Scope, StandardDeviceAuthorizationResponse, StandardErrorResponse, StandardRevocableToken,
    StandardTokenResponse, TokenResponse, TokenUrl,
};
use serde::{Deserialize, Serialize};

use crate::jwt::{self, IdTokenError};
use crate::loopback::{Listener, LoopbackError};
use crate::secret::Secret;
use crate::{AUTHORITY, ClientId, SCOPES};

/// Upper bound on how long the device code flow waits for the user.
const DEVICE_CODE_MAX_WAIT: Duration = Duration::from_secs(900);

/// How long the browser sign-in may take before the loopback gives up.
const BROWSER_MAX_WAIT: Duration = Duration::from_secs(300);

/// Timeout of every HTTP request made to Microsoft.
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

/// Largest body accepted from the token and device code endpoints. A
/// real answer (access, refresh and ID tokens) is a few kilobytes; the cap
/// keeps a broken or hostile server from filling memory.
const MAX_TOKEN_BODY: usize = 64 * 1024;

/// Hosts allowed to appear as the device code verification address.
const TRUSTED_VERIFICATION_DOMAINS: [&str; 3] =
    ["microsoft.com", "microsoftonline.com", "live.com"];

/// Extra token response fields: the OpenID Connect ID token.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct IdTokenFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id_token: Option<String>,
}

impl fmt::Debug for IdTokenFields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdTokenFields")
            .field("id_token", &self.id_token.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl ExtraTokenFields for IdTokenFields {}

type GraphTokenResponse = StandardTokenResponse<IdTokenFields, BasicTokenType>;

type GraphClient = Client<
    BasicErrorResponse,
    GraphTokenResponse,
    BasicTokenIntrospectionResponse,
    StandardRevocableToken,
    BasicRevocationErrorResponse,
    EndpointSet,
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointSet,
>;

/// Result of a successful sign-in.
pub struct Tokens {
    /// Stable account identifier taken from the validated ID token.
    pub account_id: String,
    /// Long-lived refresh token, to be stored in the keyring.
    pub refresh_token: Secret,
    /// Short-lived access token for Microsoft Graph.
    pub access_token: Secret,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("account_id", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .field("access_token", &"<redacted>")
            .finish()
    }
}

/// Result of a refresh: a new access token and, when Microsoft rotated it,
/// a new refresh token that replaces the stored one.
pub struct Refreshed {
    /// Short-lived access token for Microsoft Graph.
    pub access_token: Secret,
    /// Rotated refresh token, if one was returned.
    pub refresh_token: Option<Secret>,
}

impl fmt::Debug for Refreshed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refreshed")
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Why a sign-in or refresh failed. Variants never carry token content.
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// Microsoft could not be reached.
    #[error("impossible de joindre Microsoft ; vérifie la connexion réseau")]
    Network,
    /// Microsoft answered something this program does not understand.
    #[error("réponse inattendue de Microsoft")]
    Protocol,
    /// The refresh token is no longer valid (expired, revoked, password changed).
    #[error("la session a expiré ou a été révoquée ; relance `trimail login`{}", code_suffix(.aadsts))]
    SessionExpired {
        /// Numeric AADSTS code, when Microsoft gave one.
        aadsts: Option<u32>,
    },
    /// The user refused the consent or cancelled the sign-in.
    #[error("la connexion a été refusée ou annulée")]
    Denied,
    /// The device code expired before the user entered it.
    #[error("le code a expiré avant d'être saisi ; relance `trimail login --device-code`")]
    DeviceCodeExpired,
    /// Any other error returned by Microsoft.
    #[error("Microsoft a refusé la demande{}", code_suffix(.aadsts))]
    Rejected {
        /// Numeric AADSTS code, when Microsoft gave one.
        aadsts: Option<u32>,
    },
    /// Microsoft's answer was larger than any real token response.
    #[error("réponse de Microsoft anormalement volumineuse ; connexion annulée")]
    ResponseTooLarge,
    /// The loopback redirect failed.
    #[error(transparent)]
    Loopback(#[from] LoopbackError),
    /// The ID token returned by Microsoft failed validation.
    #[error("le jeton d'identité renvoyé par Microsoft est invalide ({0})")]
    IdToken(#[from] IdTokenError),
    /// Microsoft did not return a refresh token.
    #[error("Microsoft n'a pas renvoyé de jeton de rafraîchissement")]
    NoRefreshToken,
    /// Microsoft did not return an ID token.
    #[error("Microsoft n'a pas renvoyé de jeton d'identité")]
    NoIdToken,
    /// The device code verification address is not a Microsoft address.
    #[error("l'adresse de validation reçue n'est pas une adresse Microsoft ; connexion annulée")]
    UntrustedVerificationUri,
    /// The device code has an unexpected shape; it is not shown.
    #[error("le code de connexion reçu a un format inattendu ; connexion annulée")]
    InvalidUserCode,
}

fn code_suffix(aadsts: &Option<u32>) -> String {
    match aadsts {
        Some(code) => format!(" (code AADSTS{code})"),
        None => String::new(),
    }
}

/// Builds the HTTP client used for every call to Microsoft: HTTPS only, no
/// redirects followed, bounded timeout.
///
/// # Errors
///
/// Returns [`AuthError::Network`] when the TLS backend cannot be initialised.
pub fn http_client() -> Result<reqwest::Client, AuthError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|_| AuthError::Network)
}

/// Why one HTTP exchange with the token endpoint failed.
#[derive(Debug, thiserror::Error)]
pub enum TokenHttpError {
    /// The request could not be sent or the answer could not be read.
    #[error("network error")]
    Network,
    /// The answer is larger than [`MAX_TOKEN_BODY`].
    #[error("response too large")]
    TooLarge,
}

/// HTTP client handed to the `oauth2` crate. It reads at most `limit`
/// bytes of each answer, where the crate's own reqwest client would read
/// the whole body whatever its size.
struct CappedClient {
    http: reqwest::Client,
    limit: usize,
}

impl CappedClient {
    fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            limit: MAX_TOKEN_BODY,
        }
    }
}

impl<'c> AsyncHttpClient<'c> for CappedClient {
    type Error = TokenHttpError;
    type Future = Pin<Box<dyn Future<Output = Result<HttpResponse, Self::Error>> + Send + 'c>>;

    fn call(&'c self, request: HttpRequest) -> Self::Future {
        Box::pin(async move {
            let request =
                reqwest::Request::try_from(request).map_err(|_| TokenHttpError::Network)?;
            let resp = self
                .http
                .execute(request)
                .await
                .map_err(|_| TokenHttpError::Network)?;
            let mut builder = oauth2::http::Response::builder().status(resp.status());
            for (name, value) in resp.headers() {
                builder = builder.header(name, value);
            }
            let body = read_body_capped(resp, self.limit).await?;
            builder.body(body).map_err(|_| TokenHttpError::Network)
        })
    }
}

/// Reads at most `limit` bytes, chunk by chunk, so an oversized answer is
/// dropped before it is held in memory, whatever length was announced.
async fn read_body_capped(
    mut resp: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, TokenHttpError> {
    if resp.content_length().is_some_and(|len| len > limit as u64) {
        return Err(TokenHttpError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| TokenHttpError::Network)? {
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(TokenHttpError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn oauth_client(client_id: &ClientId) -> Result<GraphClient, AuthError> {
    let auth = AuthUrl::new(format!("{AUTHORITY}/oauth2/v2.0/authorize"))
        .map_err(|_| AuthError::Protocol)?;
    let device = DeviceAuthorizationUrl::new(format!("{AUTHORITY}/oauth2/v2.0/devicecode"))
        .map_err(|_| AuthError::Protocol)?;
    let token =
        TokenUrl::new(format!("{AUTHORITY}/oauth2/v2.0/token")).map_err(|_| AuthError::Protocol)?;
    Ok(
        Client::new(OAuthClientId::new(client_id.as_str().to_owned()))
            .set_auth_uri(auth)
            .set_device_authorization_url(device)
            .set_token_uri(token)
            .set_auth_type(AuthType::RequestBody),
    )
}

fn scopes() -> impl Iterator<Item = Scope> {
    SCOPES.iter().map(|s| Scope::new((*s).to_owned()))
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn tokens_from(resp: &GraphTokenResponse, client_id: &ClientId) -> Result<Tokens, AuthError> {
    let id_token = resp
        .extra_fields()
        .id_token
        .as_deref()
        .ok_or(AuthError::NoIdToken)?;
    let account_id = jwt::account_id_from_id_token(id_token, client_id, now_unix())?;
    let refresh_token = resp
        .refresh_token()
        .ok_or(AuthError::NoRefreshToken)?
        .secret()
        .clone();
    Ok(Tokens {
        account_id,
        refresh_token: Secret::new(refresh_token),
        access_token: Secret::new(resp.access_token().secret().clone()),
    })
}

fn map_request_error<T>(
    err: RequestTokenError<TokenHttpError, StandardErrorResponse<T>>,
) -> AuthError
where
    T: ErrorResponseType + std::fmt::Display,
{
    match err {
        RequestTokenError::ServerResponse(resp) => {
            let code = serde_json::to_value(resp.error())
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let aadsts = resp.error_description().and_then(|d| aadsts_code(d));
            classify(&code, aadsts)
        }
        RequestTokenError::Request(TokenHttpError::TooLarge) => AuthError::ResponseTooLarge,
        RequestTokenError::Request(TokenHttpError::Network) => AuthError::Network,
        RequestTokenError::Parse(_, _) | RequestTokenError::Other(_) => AuthError::Protocol,
    }
}

fn classify(code: &str, aadsts: Option<u32>) -> AuthError {
    match code {
        "invalid_grant" => AuthError::SessionExpired { aadsts },
        "access_denied" | "authorization_declined" => AuthError::Denied,
        "expired_token" => AuthError::DeviceCodeExpired,
        _ => AuthError::Rejected { aadsts },
    }
}

/// Extracts the numeric part of an `AADSTSnnnnn` code from an error
/// description, so the rest of the description (which may contain request
/// details) is never shown.
fn aadsts_code(description: &str) -> Option<u32> {
    const PREFIX: &str = "AADSTS";
    let start = description.find(PREFIX)? + PREFIX.len();
    let digits: String = description
        .get(start..)?
        .chars()
        .take_while(char::is_ascii_digit)
        .take(9)
        .collect();
    digits.parse().ok()
}

/// Longest device code shown to the user.
const MAX_USER_CODE_LEN: usize = 32;

/// The device code is printed to the terminal, so only short codes made of
/// upper-case ASCII letters, digits and dashes are shown (no escape sequences).
fn is_valid_user_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= MAX_USER_CODE_LEN
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
}

fn is_trusted_verification_url(url: &Url) -> bool {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    TRUSTED_VERIFICATION_DOMAINS.iter().any(|domain| {
        host == *domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

/// Opens `url` in the default browser. Returns `false` when the URL is not
/// HTTPS or the launcher could not be started; the caller then shows the
/// address so the user can open it by hand.
#[must_use]
pub fn open_browser(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    let mut command = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// Signs in with authorization code + PKCE through a loopback redirect.
///
/// `on_url` receives the sign-in address once the local listener is ready;
/// it is expected to open it in a browser.
///
/// # Errors
///
/// Returns [`AuthError`] when the sign-in is refused, times out, or the
/// response from Microsoft is not valid.
pub async fn login_pkce(
    client_id: &ClientId,
    on_url: impl FnOnce(&str),
) -> Result<Tokens, AuthError> {
    let loopback = Listener::bind()?;
    let redirect = RedirectUrl::new(loopback.redirect_uri()).map_err(|_| AuthError::Protocol)?;
    let client = oauth_client(client_id)?.set_redirect_uri(redirect);
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state) = client
        .authorize_url(CsrfToken::new_random)
        .add_scopes(scopes())
        .set_pkce_challenge(challenge)
        .add_extra_param("prompt", "select_account")
        .url();
    on_url(url.as_str());
    let expected_state = Secret::new(state.secret().clone());
    drop(state);
    // The listener blocks; keep it off the async worker threads.
    let code = tokio::task::spawn_blocking(move || {
        loopback.wait_for_code(expected_state.reveal(), BROWSER_MAX_WAIT)
    })
    .await
    .map_err(|_| AuthError::Protocol)??;
    let http = CappedClient::new(http_client()?);
    let resp = client
        .exchange_code(code)
        .set_pkce_verifier(verifier)
        .request_async(&http)
        .await
        .map_err(map_request_error)?;
    tokens_from(&resp, client_id)
}

/// Signs in with the device code flow.
///
/// `on_code` receives the verification address and the user code to show
/// on the terminal. The device code itself is never exposed.
///
/// # Errors
///
/// Returns [`AuthError`] when the sign-in is refused, the code expires, or
/// the response from Microsoft is not valid.
pub async fn login_device_code(
    client_id: &ClientId,
    on_code: impl FnOnce(&str, &str),
) -> Result<Tokens, AuthError> {
    let client = oauth_client(client_id)?;
    let http = CappedClient::new(http_client()?);
    let details: StandardDeviceAuthorizationResponse = client
        .exchange_device_code()
        .add_scopes(scopes())
        .request_async(&http)
        .await
        .map_err(map_request_error)?;
    let verification = details.verification_uri().url();
    if !is_trusted_verification_url(verification) {
        return Err(AuthError::UntrustedVerificationUri);
    }
    let user_code = details.user_code().secret();
    if !is_valid_user_code(user_code) {
        return Err(AuthError::InvalidUserCode);
    }
    on_code(verification.as_str(), user_code);
    let timeout = details.expires_in().min(DEVICE_CODE_MAX_WAIT);
    let resp = client
        .exchange_device_access_token(&details)
        .request_async(&http, tokio::time::sleep, Some(timeout))
        .await
        .map_err(map_request_error)?;
    tokens_from(&resp, client_id)
}

/// Exchanges a stored refresh token for a new access token.
///
/// # Errors
///
/// Returns [`AuthError::SessionExpired`] when the refresh token is no longer
/// valid, or another [`AuthError`] on network or protocol failure.
pub async fn refresh(client_id: &ClientId, refresh_token: &Secret) -> Result<Refreshed, AuthError> {
    let client = oauth_client(client_id)?;
    let http = CappedClient::new(http_client()?);
    let token = RefreshToken::new(refresh_token.reveal().to_owned());
    let resp = client
        .exchange_refresh_token(&token)
        .add_scopes(scopes())
        .request_async(&http)
        .await
        .map_err(map_request_error)?;
    Ok(Refreshed {
        access_token: Secret::new(resp.access_token().secret().clone()),
        refresh_token: resp
            .refresh_token()
            .map(|t| Secret::new(t.secret().clone())),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use oauth2::DeviceCodeErrorResponse;

    #[test]
    fn aadsts_code_is_extracted_alone() {
        assert_eq!(
            aadsts_code("AADSTS70000: The provided grant has expired. Trace ID: x"),
            Some(70000)
        );
        assert_eq!(aadsts_code("prefix AADSTS50126 suffix"), Some(50126));
        assert_eq!(aadsts_code("no code here"), None);
        assert_eq!(aadsts_code("AADSTS"), None);
        assert_eq!(aadsts_code("AADSTS99999999999999"), Some(999_999_999));
    }

    #[test]
    fn verification_url_must_be_microsoft_https() {
        let ok = |s: &str| is_trusted_verification_url(&Url::parse(s).unwrap());
        assert!(ok("https://www.microsoft.com/link"));
        assert!(ok("https://microsoft.com/devicelogin"));
        assert!(ok("https://login.live.com/oauth20_remoteconnect.srf"));
        assert!(!ok("http://www.microsoft.com/link"));
        assert!(!ok("https://evilmicrosoft.com/link"));
        assert!(!ok("https://microsoft.com.evil.example/link"));
        assert!(!ok("https://user@microsoft.com/link"));
        assert!(!ok("https://microsoft.com:8443/link"));
    }

    #[test]
    fn server_errors_are_classified() {
        let body = r#"{"error":"invalid_grant","error_description":"AADSTS70000: expired"}"#;
        let resp: BasicErrorResponse = serde_json::from_str(body).unwrap();
        let err = map_request_error(RequestTokenError::<TokenHttpError, _>::ServerResponse(resp));
        assert!(matches!(
            err,
            AuthError::SessionExpired {
                aadsts: Some(70000)
            }
        ));

        let body = r#"{"error":"authorization_declined"}"#;
        let resp: DeviceCodeErrorResponse = serde_json::from_str(body).unwrap();
        let err = map_request_error(RequestTokenError::<TokenHttpError, _>::ServerResponse(resp));
        assert!(matches!(err, AuthError::Denied));

        let body = r#"{"error":"expired_token"}"#;
        let resp: DeviceCodeErrorResponse = serde_json::from_str(body).unwrap();
        let err = map_request_error(RequestTokenError::<TokenHttpError, _>::ServerResponse(resp));
        assert!(matches!(err, AuthError::DeviceCodeExpired));

        let body = r#"{"error":"invalid_client","error_description":"AADSTS700016: x"}"#;
        let resp: BasicErrorResponse = serde_json::from_str(body).unwrap();
        let err = map_request_error(RequestTokenError::<TokenHttpError, _>::ServerResponse(resp));
        assert!(matches!(
            err,
            AuthError::Rejected {
                aadsts: Some(700_016)
            }
        ));
    }

    #[test]
    fn error_messages_never_contain_the_description() {
        let body = r#"{"error":"invalid_grant","error_description":"AADSTS70000: secret-detail"}"#;
        let resp: BasicErrorResponse = serde_json::from_str(body).unwrap();
        let err = map_request_error(RequestTokenError::<TokenHttpError, _>::ServerResponse(resp));
        let shown = err.to_string();
        assert!(shown.contains("AADSTS70000"));
        assert!(!shown.contains("secret-detail"));
    }

    #[test]
    fn debug_output_is_redacted() {
        let tokens = Tokens {
            account_id: "acct-123".into(),
            refresh_token: "rt-secret".into(),
            access_token: "at-secret".into(),
        };
        let shown = format!("{tokens:?}");
        assert!(!shown.contains("acct-123"));
        assert!(!shown.contains("rt-secret"));
        assert!(!shown.contains("at-secret"));

        let refreshed = Refreshed {
            access_token: "at-secret".into(),
            refresh_token: Some("rt-secret".into()),
        };
        let shown = format!("{refreshed:?}");
        assert!(!shown.contains("secret"));

        let fields = IdTokenFields {
            id_token: Some("eyJ.secret.sig".into()),
        };
        assert!(!format!("{fields:?}").contains("secret"));
    }

    #[test]
    fn open_browser_rejects_non_https() {
        assert!(!open_browser("http://example.com"));
        assert!(!open_browser("file:///etc/passwd"));
    }

    #[test]
    fn user_code_shape_is_checked() {
        for good in ["ABCD1234", "A1B2-C3D4", "X"] {
            assert!(is_valid_user_code(good), "{good}");
        }
        let too_long = "A".repeat(MAX_USER_CODE_LEN + 1);
        for bad in [
            "",
            "abcd",
            "AB CD",
            "AB\u{1b}[2J",
            "ABC\n",
            "ÀBC",
            &too_long,
        ] {
            assert!(!is_valid_user_code(bad), "{bad:?}");
        }
    }

    /// Serves one raw HTTP answer on 127.0.0.1 and returns its address.
    async fn serve_once(answer: String) -> std::io::Result<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/token", listener.local_addr()?);
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await?;
            let mut request = Vec::new();
            let mut buf = [0_u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut buf).await?;
                if read == 0 {
                    break;
                }
                request.extend_from_slice(buf.get(..read).unwrap_or_default());
            }
            // The client may hang up early on an oversized answer.
            let _ = stream.write_all(answer.as_bytes()).await;
            let _ = stream.shutdown().await;
            Ok::<(), std::io::Error>(())
        });
        Ok(url)
    }

    fn local_capped(limit: usize) -> CappedClient {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        CappedClient { http, limit }
    }

    fn post(url: &str) -> HttpRequest {
        oauth2::http::Request::builder()
            .method("POST")
            .uri(url)
            .body(b"grant_type=x".to_vec())
            .unwrap()
    }

    #[tokio::test]
    async fn small_answer_is_passed_through() {
        let body = r#"{"access_token":"a"}"#;
        let url = serve_once(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ))
        .await
        .unwrap();
        let resp = local_capped(64).call(post(&url)).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.body(), body.as_bytes());
        assert_eq!(
            resp.headers().get("content-type").unwrap(),
            "application/json"
        );
    }

    #[tokio::test]
    async fn announced_oversized_answer_is_refused() {
        let body = "x".repeat(100);
        let url = serve_once(format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ))
        .await
        .unwrap();
        let err = local_capped(64).call(post(&url)).await.unwrap_err();
        assert!(matches!(err, TokenHttpError::TooLarge));
    }

    #[tokio::test]
    async fn unannounced_oversized_answer_is_refused() {
        // Chunked: no Content-Length, so only the running count can stop it.
        let chunk = "y".repeat(40);
        let url = serve_once(format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n28\r\n{chunk}\r\n28\r\n{chunk}\r\n0\r\n\r\n"
        ))
        .await
        .unwrap();
        let err = local_capped(64).call(post(&url)).await.unwrap_err();
        assert!(matches!(err, TokenHttpError::TooLarge));
    }

    #[test]
    fn oversized_answer_maps_to_its_own_error() {
        let err = map_request_error::<oauth2::basic::BasicErrorResponseType>(
            RequestTokenError::Request(TokenHttpError::TooLarge),
        );
        assert!(matches!(err, AuthError::ResponseTooLarge));
        let err = map_request_error::<oauth2::basic::BasicErrorResponseType>(
            RequestTokenError::Request(TokenHttpError::Network),
        );
        assert!(matches!(err, AuthError::Network));
    }
}
