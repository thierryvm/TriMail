//! Pulls Microsoft Graph delta pages into the local cache (ADR 0008).
//!
//! [`sync_folder`] drives the loop: it starts from the saved resume link
//! (or a fresh delta query), applies each page with [`crate::delta`], and
//! starts the folder over when Graph says the sync state is gone.
//!
//! Fetching a page is behind [`PageSource`], so the loop is tested without
//! network. [`GraphSource`] is the real one: one bearer request per page,
//! throttling handled by [`crate::throttle`], body size capped.

use std::fmt;
use std::future::Future;

use serde_json::Value;
use thiserror::Error;

use crate::cache::{CacheError, MailCache};
use crate::delta::{self, Change, DeltaError, GRAPH_ORIGIN, Next};
use crate::throttle::{self, Failure, RetryError, RetryPolicy, Sleeper};

/// Well-known folders `trimail sync` accepts, with their French name.
///
/// Only these names are put in a URL: a free-form folder id would let a
/// typo or a crafted value change the request path.
pub const FOLDERS: [(&str, &str); 6] = [
    ("inbox", "Boîte de réception"),
    ("archive", "Archive"),
    ("sentitems", "Éléments envoyés"),
    ("drafts", "Brouillons"),
    ("junkemail", "Courrier indésirable"),
    ("deleteditems", "Éléments supprimés"),
];

/// Fields asked from Graph: exactly what [`crate::cache::MessageMeta`] keeps.
pub const DELTA_SELECT: &str = "from,subject,receivedDateTime,isRead,flag";

/// Page size requested through `Prefer: odata.maxpagesize`.
pub const PAGE_SIZE: u32 = 50;

/// Largest delta page body accepted. A page of [`PAGE_SIZE`] metadata
/// entries is far below this.
pub const MAX_PAGE_BODY: usize = 4 * 1024 * 1024;

/// Largest error body read to find the Graph error code.
const MAX_ERROR_BODY: usize = 16 * 1024;

/// Pages followed in one run before giving up, so a server that keeps
/// answering with new links cannot keep TriMail busy forever.
pub const MAX_PAGES: u32 = 20_000;

/// Whether `folder` is one of [`FOLDERS`].
#[must_use]
pub fn is_known_folder(folder: &str) -> bool {
    FOLDERS.iter().any(|(name, _)| *name == folder)
}

/// First delta query of a well-known folder, or `None` for an unknown one.
#[must_use]
pub fn initial_url(folder: &str) -> Option<String> {
    is_known_folder(folder).then(|| {
        format!("{GRAPH_ORIGIN}v1.0/me/mailFolders/{folder}/messages/delta?$select={DELTA_SELECT}")
    })
}

/// Why fetching one page failed.
///
/// Never carries the URL, the token or any body text.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FetchError {
    /// Graph answered with an error status.
    #[error("Microsoft Graph answered HTTP {status}")]
    Http {
        /// HTTP status code.
        status: u16,
        /// `error.code` of the Graph error body, when there is one.
        code: Option<String>,
    },
    /// The request did not complete.
    #[error("network error")]
    Network,
    /// The body is larger than [`MAX_PAGE_BODY`].
    #[error("response too large")]
    TooLarge,
    /// The body is not JSON.
    #[error("response is not JSON")]
    Parse,
    /// Still throttled after every retry.
    #[error("still throttled after {attempts} attempts")]
    Throttled {
        /// Attempts made.
        attempts: u32,
    },
    /// Refused to send the token to a URL outside Microsoft Graph.
    #[error("URL outside Microsoft Graph refused")]
    ForeignUrl,
}

/// Something that returns the JSON body of one delta page.
pub trait PageSource {
    /// Fetches `url`.
    fn fetch(&mut self, url: &str) -> impl Future<Output = Result<Value, FetchError>>;
}

/// Why a folder sync stopped.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SyncError {
    /// Not one of [`FOLDERS`].
    #[error("unknown folder")]
    UnknownFolder,
    /// A page could not be fetched.
    #[error(transparent)]
    Fetch(#[from] FetchError),
    /// A page could not be used.
    #[error(transparent)]
    Delta(#[from] DeltaError),
    /// The cache failed.
    #[error(transparent)]
    Cache(#[from] CacheError),
    /// Graph still reports a dead sync state right after a fresh start.
    #[error("sync state refused again after a full restart")]
    ResyncLoop,
    /// More than [`MAX_PAGES`] pages in one run.
    #[error("too many delta pages in one run")]
    TooManyPages,
}

/// What one folder sync did. Counts only, no mail content.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SyncStats {
    /// Pages applied.
    pub pages: u32,
    /// New or changed messages.
    pub upserts: usize,
    /// Removals received (deleted or moved out of the folder).
    pub removals: usize,
    /// Whether the folder was cleared and synced again from scratch.
    pub restarted: bool,
}

/// Syncs one well-known folder into `cache`.
///
/// Resumes from the saved link when there is one. Each page is applied and
/// its link saved before the next is fetched, so an interrupted run loses
/// nothing. When Graph answers that the sync state is gone (HTTP 410 or
/// `syncStateNotFound`), the folder is cleared once and synced again.
///
/// # Errors
///
/// See [`SyncError`]. Pages applied before the error stay in the cache.
pub async fn sync_folder<C, S>(
    cache: &mut C,
    folder: &str,
    source: &mut S,
) -> Result<SyncStats, SyncError>
where
    C: MailCache + ?Sized,
    S: PageSource,
{
    let fresh = initial_url(folder).ok_or(SyncError::UnknownFolder)?;
    let mut stats = SyncStats::default();
    // A saved link is re-checked: the cache file is not trusted to decide
    // where the token goes.
    let mut url = match cache.delta_link(folder)? {
        Some(link) if link.starts_with(GRAPH_ORIGIN) => link,
        _ => {
            // An initial delta query never reports removals, so anything
            // already cached without a usable link (an interrupted first
            // page, a rejected link) would stay forever. Start clean.
            cache.clear_folder(folder)?;
            fresh.clone()
        }
    };
    loop {
        if stats.pages >= MAX_PAGES {
            return Err(SyncError::TooManyPages);
        }
        let body = match source.fetch(&url).await {
            Ok(body) => body,
            Err(FetchError::Http { status, code })
                if delta::needs_full_resync(status, code.as_deref()) =>
            {
                if stats.restarted {
                    return Err(SyncError::ResyncLoop);
                }
                cache.clear_folder(folder)?;
                stats = SyncStats {
                    restarted: true,
                    ..SyncStats::default()
                };
                url.clone_from(&fresh);
                continue;
            }
            Err(err) => return Err(err.into()),
        };
        let page = delta::parse_page(&body, folder)?;
        delta::apply_page(cache, folder, &page)?;
        stats.pages = stats.pages.saturating_add(1);
        for change in &page.changes {
            match change {
                Change::Upsert(_) => stats.upserts = stats.upserts.saturating_add(1),
                Change::Removed(_) => stats.removals = stats.removals.saturating_add(1),
            }
        }
        match page.next {
            Next::Page(link) => url = link,
            Next::Done(_) => return Ok(stats),
        }
    }
}

/// Fetches delta pages from Microsoft Graph with a bearer token.
pub struct GraphSource<S> {
    http: reqwest::Client,
    access_token: String,
    policy: RetryPolicy,
    sleeper: S,
}

impl<S> fmt::Debug for GraphSource<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GraphSource")
            .field("access_token", &"<redacted>")
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

impl<S: Sleeper> GraphSource<S> {
    /// A source that uses `http` (expected from [`crate::auth::http_client`],
    /// which follows no redirect) and `access_token`.
    #[must_use]
    pub fn new(
        http: reqwest::Client,
        access_token: String,
        policy: RetryPolicy,
        sleeper: S,
    ) -> Self {
        Self {
            http,
            access_token,
            policy,
            sleeper,
        }
    }

    async fn attempt(&self, url: &str) -> Result<Value, Failure<FetchError>> {
        let resp = self
            .http
            .get(url)
            .bearer_auth(&self.access_token)
            .header(reqwest::header::ACCEPT, "application/json")
            .header("Prefer", format!("odata.maxpagesize={PAGE_SIZE}"))
            .send()
            .await
            .map_err(|_| Failure::Fatal(FetchError::Network))?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(throttle::parse_retry_after);
        let ok = resp.status().is_success();
        let limit = if ok { MAX_PAGE_BODY } else { MAX_ERROR_BODY };
        let body = read_capped(resp, limit).await;
        classify(status, retry_after, body)
    }
}

impl<S: Sleeper> PageSource for GraphSource<S> {
    async fn fetch(&mut self, url: &str) -> Result<Value, FetchError> {
        if !url.starts_with(GRAPH_ORIGIN) {
            return Err(FetchError::ForeignUrl);
        }
        let this = &*self;
        throttle::run_with_retry(&this.policy, &this.sleeper, throttle::clock_jitter, || {
            this.attempt(url)
        })
        .await
        .map_err(|err| match err {
            RetryError::GaveUp { attempts } => FetchError::Throttled { attempts },
            RetryError::Fatal(err) => err,
        })
    }
}

/// Reads at most `limit` bytes, chunk by chunk, so an oversized body is
/// dropped before it is held in memory, whatever length was announced.
async fn read_capped(mut resp: reqwest::Response, limit: usize) -> Result<Vec<u8>, FetchError> {
    if resp.content_length().is_some_and(|len| len > limit as u64) {
        return Err(FetchError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| FetchError::Network)? {
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Turns one HTTP answer into a page, a retry, or an error.
///
/// Any status outside 2xx is an error, redirects included: the client
/// follows none, so a 3xx never sends the token anywhere.
fn classify(
    status: u16,
    retry_after: Option<std::time::Duration>,
    body: Result<Vec<u8>, FetchError>,
) -> Result<Value, Failure<FetchError>> {
    if throttle::is_retryable(status) {
        return Err(Failure::Throttled { retry_after });
    }
    if !(200..300).contains(&status) {
        let code = body.ok().and_then(|bytes| error_code(&bytes));
        return Err(Failure::Fatal(FetchError::Http { status, code }));
    }
    let bytes = body.map_err(Failure::Fatal)?;
    serde_json::from_slice(&bytes).map_err(|_| Failure::Fatal(FetchError::Parse))
}

/// `error.code` of a Graph error body, kept only when it looks like a code.
fn error_code(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let code = value.pointer("/error/code")?.as_str()?;
    let plausible = !code.is_empty()
        && code.len() <= 64
        && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    plausible.then(|| code.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::MemoryCache;
    use crate::cache::tests::meta;
    use serde_json::json;
    use std::collections::VecDeque;

    /// Serves canned answers and records the URLs asked.
    struct Script {
        answers: VecDeque<Result<Value, FetchError>>,
        asked: Vec<String>,
    }

    impl Script {
        fn new(answers: Vec<Result<Value, FetchError>>) -> Self {
            Self {
                answers: answers.into(),
                asked: Vec::new(),
            }
        }
    }

    impl PageSource for Script {
        async fn fetch(&mut self, url: &str) -> Result<Value, FetchError> {
            self.asked.push(url.to_owned());
            self.answers.pop_front().unwrap_or(Err(FetchError::Network))
        }
    }

    fn link(token: &str) -> String {
        format!("{GRAPH_ORIGIN}v1.0/me/mailFolders/inbox/messages/delta?{token}")
    }

    fn page(ids: &[&str], next: Option<&str>, done: Option<&str>) -> Value {
        let value: Vec<Value> = ids
            .iter()
            .map(|id| match id.strip_prefix('-') {
                Some(removed) => json!({ "id": removed, "@removed": { "reason": "deleted" } }),
                None => json!({ "id": id, "subject": "s" }),
            })
            .collect();
        let mut body = json!({ "value": value });
        if let Some(next) = next {
            body["@odata.nextLink"] = json!(link(next));
        }
        if let Some(done) = done {
            body["@odata.deltaLink"] = json!(link(done));
        }
        body
    }

    fn gone() -> Result<Value, FetchError> {
        Err(FetchError::Http {
            status: 410,
            code: None,
        })
    }

    #[test]
    fn initial_url_only_for_known_folders() {
        assert_eq!(
            initial_url("inbox").as_deref(),
            Some(
                "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages/delta?$select=from,subject,receivedDateTime,isRead,flag"
            )
        );
        for bad in ["", "Inbox", "inbox/../../users", "inbox?x=1", "AAMkAD"] {
            assert_eq!(initial_url(bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn first_sync_follows_pages_and_keeps_delta_link() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        let mut source = Script::new(vec![
            Ok(page(&["m1", "m2"], Some("skip=1"), None)),
            Ok(page(&["m3", "-m1"], None, Some("delta=1"))),
        ]);
        let stats = sync_folder(&mut cache, "inbox", &mut source).await?;
        assert_eq!(
            stats,
            SyncStats {
                pages: 2,
                upserts: 3,
                removals: 1,
                restarted: false
            }
        );
        assert_eq!(source.asked[0], initial_url("inbox").unwrap_or_default());
        assert_eq!(source.asked[1], link("skip=1"));
        assert_eq!(cache.folder_len("inbox")?, 2);
        assert_eq!(cache.delta_link("inbox")?, Some(link("delta=1")));
        Ok(())
    }

    #[tokio::test]
    async fn next_sync_resumes_from_saved_link() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        cache.set_delta_link("inbox", &link("delta=1"))?;
        let mut source = Script::new(vec![Ok(page(&[], None, Some("delta=2")))]);
        sync_folder(&mut cache, "inbox", &mut source).await?;
        assert_eq!(source.asked, vec![link("delta=1")]);
        assert_eq!(cache.delta_link("inbox")?, Some(link("delta=2")));
        Ok(())
    }

    #[tokio::test]
    async fn interrupted_sync_keeps_applied_pages_and_resume_point() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        let mut source = Script::new(vec![
            Ok(page(&["m1"], Some("skip=1"), None)),
            Err(FetchError::Network),
        ]);
        let result = sync_folder(&mut cache, "inbox", &mut source).await;
        assert_eq!(result, Err(SyncError::Fetch(FetchError::Network)));
        assert!(cache.message("m1")?.is_some());
        assert_eq!(cache.delta_link("inbox")?, Some(link("skip=1")));
        Ok(())
    }

    #[tokio::test]
    async fn dead_sync_state_clears_folder_and_starts_over() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("stale", "inbox"))?;
        cache.upsert_message(meta("other", "archive"))?;
        cache.set_delta_link("inbox", &link("delta=old"))?;
        let mut source = Script::new(vec![
            Err(FetchError::Http {
                status: 400,
                code: Some("syncStateNotFound".to_owned()),
            }),
            Ok(page(&["fresh"], None, Some("delta=new"))),
        ]);
        let stats = sync_folder(&mut cache, "inbox", &mut source).await?;
        assert!(stats.restarted);
        assert_eq!(source.asked[1], initial_url("inbox").unwrap_or_default());
        assert!(cache.message("stale")?.is_none());
        assert!(cache.message("fresh")?.is_some());
        assert!(cache.message("other")?.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn restart_happens_only_once() {
        let mut cache = MemoryCache::new();
        let mut source = Script::new(vec![gone(), gone()]);
        let result = sync_folder(&mut cache, "inbox", &mut source).await;
        assert_eq!(result, Err(SyncError::ResyncLoop));
    }

    #[tokio::test]
    async fn foreign_saved_link_is_ignored() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("ghost", "inbox"))?;
        cache.set_delta_link("inbox", "https://evil.example/steal")?;
        let mut source = Script::new(vec![Ok(page(&[], None, Some("delta=1")))]);
        sync_folder(&mut cache, "inbox", &mut source).await?;
        assert_eq!(source.asked, vec![initial_url("inbox").unwrap_or_default()]);
        assert!(cache.message("ghost")?.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn fresh_start_drops_messages_cached_without_a_link() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("ghost", "inbox"))?;
        cache.upsert_message(meta("kept", "archive"))?;
        let mut source = Script::new(vec![Ok(page(&["m1"], None, Some("delta=1")))]);
        sync_folder(&mut cache, "inbox", &mut source).await?;
        assert!(cache.message("ghost")?.is_none());
        assert!(cache.message("m1")?.is_some());
        assert!(cache.message("kept")?.is_some());
        assert_eq!(cache.folder_len("inbox")?, 1);
        Ok(())
    }

    #[tokio::test]
    async fn unknown_folder_sends_nothing() {
        let mut cache = MemoryCache::new();
        let mut source = Script::new(vec![]);
        let result = sync_folder(&mut cache, "../users", &mut source).await;
        assert_eq!(result, Err(SyncError::UnknownFolder));
        assert!(source.asked.is_empty());
    }

    #[tokio::test]
    async fn other_http_errors_stop_the_sync() {
        let mut cache = MemoryCache::new();
        let mut source = Script::new(vec![Err(FetchError::Http {
            status: 401,
            code: None,
        })]);
        let result = sync_folder(&mut cache, "inbox", &mut source).await;
        assert_eq!(
            result,
            Err(SyncError::Fetch(FetchError::Http {
                status: 401,
                code: None
            }))
        );
    }

    #[tokio::test]
    async fn graph_source_refuses_foreign_urls() -> Result<(), crate::auth::AuthError> {
        let http = crate::auth::http_client()?;
        let mut source = GraphSource::new(
            http,
            "token".to_owned(),
            RetryPolicy::default(),
            throttle::TokioSleeper,
        );
        for url in [
            "https://evil.example/x",
            "https://graph.microsoft.com.evil.example/x",
            "http://graph.microsoft.com/v1.0/x",
        ] {
            assert_eq!(
                source.fetch(url).await,
                Err(FetchError::ForeignUrl),
                "{url}"
            );
        }
        assert!(!format!("{source:?}").contains("token\""));
        Ok(())
    }

    #[test]
    fn classify_maps_statuses() {
        let wait = Some(std::time::Duration::from_secs(3));
        for status in [429, 503, 504] {
            assert!(matches!(
                classify(status, wait, Ok(Vec::new())),
                Err(Failure::Throttled { retry_after }) if retry_after == wait
            ));
        }
        // Redirects are errors: the token never follows them.
        for status in [301, 302, 307, 308] {
            assert!(matches!(
                classify(status, None, Ok(Vec::new())),
                Err(Failure::Fatal(FetchError::Http { status: s, code: None })) if s == status
            ));
        }
        let gone = br#"{"error":{"code":"syncStateNotFound","message":"x"}}"#.to_vec();
        assert!(matches!(
            classify(400, None, Ok(gone)),
            Err(Failure::Fatal(FetchError::Http { status: 400, code: Some(code) }))
                if code == "syncStateNotFound"
        ));
        assert!(matches!(
            classify(200, None, Ok(b"not json".to_vec())),
            Err(Failure::Fatal(FetchError::Parse))
        ));
        assert!(matches!(
            classify(200, None, Err(FetchError::TooLarge)),
            Err(Failure::Fatal(FetchError::TooLarge))
        ));
        assert!(matches!(
            classify(200, None, Ok(br#"{"value":[]}"#.to_vec())),
            Ok(value) if value["value"].is_array()
        ));
    }

    #[test]
    fn error_code_rejects_odd_values() {
        assert_eq!(error_code(br#"{"error":{"code":"a b"}}"#), None);
        assert_eq!(error_code(br#"{"error":{"code":""}}"#), None);
        assert_eq!(error_code(b"<html>"), None);
        let long = format!(r#"{{"error":{{"code":"{}"}}}}"#, "a".repeat(65));
        assert_eq!(error_code(long.as_bytes()), None);
    }

    #[test]
    fn errors_print_no_url() {
        for err in [
            FetchError::ForeignUrl,
            FetchError::Http {
                status: 410,
                code: Some("syncStateNotFound".to_owned()),
            },
        ] {
            let message = err.to_string();
            assert!(!message.contains("http"), "{message}");
        }
    }
}
