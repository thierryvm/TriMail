//! Pulls Microsoft Graph delta pages into the local cache (ADR 0008).
//!
//! [`sync_folder`] drives the loop: it starts from the saved resume link
//! (or a fresh delta query), applies each page with [`crate::delta`], and
//! starts the folder over when Graph says the sync state is gone. Every
//! link is checked to be a mail folder delta query before it is followed
//! or saved, a link seen twice stops the run, and [`sync_folder_until`]
//! adds a deadline.
//!
//! Fetching a page is behind [`PageSource`], so the loop is tested without
//! network. [`GraphSource`] is the real one: one bearer request per page,
//! throttling and network errors retried through [`crate::throttle`]
//! within a per-run budget, the access token renewed once on a 401, body
//! size capped.

use std::cell::Cell;
use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use serde_json::Value;
use thiserror::Error;

use crate::cache::{CacheError, MailCache};
use crate::delta::{self, Change, DeltaError, GRAPH_ORIGIN, Next};
use crate::secret::Secret;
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
pub const DELTA_SELECT: &str =
    "from,toRecipients,subject,receivedDateTime,isRead,flag,inferenceClassification";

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

/// Wall-clock time one `trimail sync` run may spend. Every applied page is
/// saved, so the next run carries on from where this one stopped.
pub const RUN_TIME_BUDGET: Duration = Duration::from_secs(2 * 60 * 60);

/// Retries (throttling or network) one [`GraphSource`] may spend over the
/// whole run, on top of the per-request limit of [`RetryPolicy`].
pub const RETRY_BUDGET: u32 = 40;

/// Access-token renewals one [`GraphSource`] may ask for in a run.
pub const MAX_TOKEN_REFRESHES: u32 = 3;

/// Longest folder id accepted in a delta link.
const MAX_FOLDER_ID: usize = 512;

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

/// First delta query of a folder known by its Graph id (a folder Thierry
/// created), or `None` when `id` does not look like a Graph folder id.
///
/// Graph ids are long base64; the length floor keeps short words such as a
/// mistyped well-known name from being taken for an id.
#[must_use]
pub fn folder_id_url(id: &str) -> Option<String> {
    (id.len() >= MIN_FOLDER_ID && !id.contains('%') && is_folder_id(id)).then(|| {
        format!("{GRAPH_ORIGIN}v1.0/me/mailFolders/{id}/messages/delta?$select={DELTA_SELECT}")
    })
}

/// Shortest string taken as a Graph folder id.
const MIN_FOLDER_ID: usize = 32;

/// Whether `link` is a Graph delta query of one mail folder's messages.
///
/// The host check alone keeps the token on Microsoft Graph; this one also
/// keeps a tampered cache or an odd answer from pointing the sync at
/// another Graph resource. Accepted path, case-insensitive:
/// `v1.0/me/mailFolders/<id>` or `v1.0/me/mailFolders('<id>')`, then
/// `/messages/delta` or `/messages/microsoft.graph.delta`, with or without
/// `()`. The id is URL-safe base64 or a well-known name; the only escapes
/// allowed in it are `%3D` (`=`) and `%2B` (`+`), so no `/` or `.` can hide
/// there. The query string belongs to Graph and is not inspected, apart
/// from refusing a fragment, a backslash, whitespace and control
/// characters anywhere in the link.
#[must_use]
pub fn is_delta_link(link: &str) -> bool {
    if link
        .bytes()
        .any(|b| b == b'#' || b == b'\\' || !b.is_ascii_graphic())
    {
        return false;
    }
    // The origin is matched as written, like the check in `fetch`, so a
    // link passing here is never refused there as foreign.
    if !link.starts_with(GRAPH_ORIGIN) {
        return false;
    }
    let path = link.split_once('?').map_or(link, |(path, _)| path);
    let prefix = format!("{GRAPH_ORIGIN}v1.0/me/mailfolders");
    let Some(rest) = strip_prefix_ignore_case(path, &prefix) else {
        return false;
    };
    let Some(folder) = [
        "/messages/delta",
        "/messages/delta()",
        "/messages/microsoft.graph.delta",
        "/messages/microsoft.graph.delta()",
    ]
    .iter()
    .find_map(|suffix| strip_suffix_ignore_case(rest, suffix)) else {
        return false;
    };
    let id = if let Some(plain) = folder.strip_prefix('/') {
        plain
    } else if let Some(quoted) = folder.strip_prefix("('").and_then(|f| f.strip_suffix("')")) {
        quoted
    } else {
        return false;
    };
    is_folder_id(id)
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        text.get(prefix.len()..)
    } else {
        None
    }
}

fn strip_suffix_ignore_case<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let cut = text.len().checked_sub(suffix.len())?;
    let tail = text.get(cut..)?;
    if tail.eq_ignore_ascii_case(suffix) {
        text.get(..cut)
    } else {
        None
    }
}

/// URL-safe base64 or a well-known name, `%3D` / `%2B` as the only escapes.
fn is_folder_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_FOLDER_ID {
        return false;
    }
    let bytes = id.as_bytes();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            match bytes.get(i + 1..i + 3) {
                Some(hex) if hex.eq_ignore_ascii_case(b"3d") || hex.eq_ignore_ascii_case(b"2b") => {
                    i += 3;
                }
                _ => return false,
            }
        } else if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'+') {
            i += 1;
        } else {
            return false;
        }
    }
    true
}

/// Fingerprint of a link, so the run remembers what it followed without
/// keeping every link (they carry sync tokens) in memory.
fn link_hash(link: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    link.hash(&mut hasher);
    hasher.finish()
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
    /// Still throttled, or still unreachable, after every retry.
    #[error("still throttled or unreachable after {attempts} attempts")]
    Throttled {
        /// Attempts made.
        attempts: u32,
    },
    /// Refused to send the token to a URL outside Microsoft Graph.
    #[error("URL outside Microsoft Graph refused")]
    ForeignUrl,
    /// The run already spent its [`RETRY_BUDGET`].
    #[error("retry budget of this run spent")]
    RetryBudget,
    /// Graph answered 401 and no new access token could be had.
    #[error("access token could not be renewed")]
    TokenRefresh,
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
    /// Graph sent a link that is not a mail folder delta query.
    #[error("unexpected sync link refused")]
    UnexpectedLink,
    /// Graph sent a link already followed in this run.
    #[error("Graph sent the same sync link twice")]
    Stuck,
    /// The deadline passed; what was applied before it is kept.
    #[error("sync time budget spent")]
    OutOfTime,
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
    sync_folder_inner(cache, folder, source, None).await
}

/// [`sync_folder`] that stops with [`SyncError::OutOfTime`] once `deadline`
/// has passed. The check runs before each page, so a page is never cut in
/// half and the next run resumes after the last applied one.
///
/// # Errors
///
/// See [`SyncError`]. Pages applied before the error stay in the cache.
pub async fn sync_folder_until<C, S>(
    cache: &mut C,
    folder: &str,
    source: &mut S,
    deadline: Instant,
) -> Result<SyncStats, SyncError>
where
    C: MailCache + ?Sized,
    S: PageSource,
{
    sync_folder_inner(cache, folder, source, Some(deadline)).await
}

async fn sync_folder_inner<C, S>(
    cache: &mut C,
    folder: &str,
    source: &mut S,
    deadline: Option<Instant>,
) -> Result<SyncStats, SyncError>
where
    C: MailCache + ?Sized,
    S: PageSource,
{
    let fresh = initial_url(folder)
        .or_else(|| folder_id_url(folder))
        .ok_or(SyncError::UnknownFolder)?;
    let mut stats = SyncStats::default();
    let mut followed: HashSet<u64> = HashSet::new();
    // A saved link is re-checked: the cache file is not trusted to decide
    // where the token goes, nor which resource is read.
    let mut url = match cache.delta_link(folder)? {
        Some(link) if is_delta_link(&link) => link,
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
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(SyncError::OutOfTime);
        }
        if !followed.insert(link_hash(&url)) {
            return Err(SyncError::Stuck);
        }
        // The deadline also bounds a fetch stuck in retries or waits; a
        // dropped fetch has saved nothing.
        let fetched = match deadline {
            Some(deadline) => tokio::time::timeout_at(deadline.into(), source.fetch(&url))
                .await
                .map_err(|_| SyncError::OutOfTime)?,
            None => source.fetch(&url).await,
        };
        let body = match fetched {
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
                followed.clear();
                url.clone_from(&fresh);
                continue;
            }
            Err(err) => return Err(err.into()),
        };
        let page = delta::parse_page(&body, folder)?;
        // Checked before apply_page, which saves the link.
        let (Next::Page(link) | Next::Done(link)) = &page.next;
        if !is_delta_link(link) {
            return Err(SyncError::UnexpectedLink);
        }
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

/// Gives a new access token when Graph rejects the current one (401), for
/// example when a long sync outlives the token's hour.
pub trait TokenSource {
    /// A new access token, or `None` when none can be had.
    fn fresh_token(&mut self) -> impl Future<Output = Option<Secret>>;
}

/// A [`TokenSource`] that never renews: a 401 ends the run.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRefresh;

impl TokenSource for NoRefresh {
    fn fresh_token(&mut self) -> impl Future<Output = Option<Secret>> {
        std::future::ready(None)
    }
}

/// Fetches delta pages from Microsoft Graph with a bearer token.
pub struct GraphSource<S, T> {
    http: reqwest::Client,
    access_token: Secret,
    policy: RetryPolicy,
    sleeper: S,
    tokens: T,
    retries_left: Cell<u32>,
    refreshes_left: u32,
}

impl<S, T> fmt::Debug for GraphSource<S, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GraphSource")
            .field("access_token", &"<redacted>")
            .field("policy", &self.policy)
            .field("retries_left", &self.retries_left.get())
            .field("refreshes_left", &self.refreshes_left)
            .finish_non_exhaustive()
    }
}

impl<S: Sleeper, T: TokenSource> GraphSource<S, T> {
    /// A source that uses `http` (expected from [`crate::auth::http_client`],
    /// which follows no redirect) and `access_token`, renewed through
    /// `tokens` on a 401. It may spend [`RETRY_BUDGET`] retries and
    /// [`MAX_TOKEN_REFRESHES`] renewals over its lifetime: build one per run.
    #[must_use]
    pub fn new(
        http: reqwest::Client,
        access_token: Secret,
        policy: RetryPolicy,
        sleeper: S,
        tokens: T,
    ) -> Self {
        Self {
            http,
            access_token,
            policy,
            sleeper,
            tokens,
            retries_left: Cell::new(RETRY_BUDGET),
            refreshes_left: MAX_TOKEN_REFRESHES,
        }
    }

    /// [`PageSource::fetch`] without the origin check, so tests can point
    /// it at a local server. Renews the token once on a 401.
    async fn fetch_unchecked(&mut self, url: &str) -> Result<Value, FetchError> {
        let bytes = self.bytes_unchecked(url, Body::Json).await?;
        serde_json::from_slice(&bytes).map_err(|_| FetchError::Parse)
    }

    /// Fetches `url` as raw bytes, at most `limit` of them: the MIME
    /// content of a message (`.../$value`) for the backup. Same origin
    /// check, retries and token renewal as [`PageSource::fetch`].
    ///
    /// # Errors
    ///
    /// The same as [`PageSource::fetch`]; [`FetchError::TooLarge`] past
    /// `limit`.
    pub async fn fetch_bytes(&mut self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError> {
        if !url.starts_with(GRAPH_ORIGIN) {
            return Err(FetchError::ForeignUrl);
        }
        self.bytes_unchecked(url, Body::Raw(limit)).await
    }

    /// Gives back the per-run budgets. A backup calls it before each
    /// message, so a long run is bounded per message (by the
    /// [`RetryPolicy`]) instead of being cut off after a few hiccups.
    pub fn new_round(&mut self) {
        self.retries_left.set(RETRY_BUDGET);
        self.refreshes_left = MAX_TOKEN_REFRESHES;
    }

    async fn bytes_unchecked(&mut self, url: &str, body: Body) -> Result<Vec<u8>, FetchError> {
        match self.fetch_once(url, body).await {
            Err(FetchError::Http { status: 401, .. }) if self.refreshes_left > 0 => {
                self.refreshes_left = self.refreshes_left.saturating_sub(1);
                let token = self
                    .tokens
                    .fresh_token()
                    .await
                    .ok_or(FetchError::TokenRefresh)?;
                self.access_token = token;
                self.fetch_once(url, body).await
            }
            other => other,
        }
    }

    /// One request, retried on throttling and network errors while both
    /// the policy and the run budget allow.
    async fn fetch_once(&self, url: &str, body: Body) -> Result<Vec<u8>, FetchError> {
        // A retry is taken from the budget when the failure happens, before
        // any wait, so a spent budget ends the fetch without sleeping first.
        throttle::run_with_retry(
            &self.policy,
            &self.sleeper,
            throttle::clock_jitter,
            || async move {
                match self.attempt(url, body).await {
                    Err(Failure::Throttled { .. }) if !self.take_retry() => {
                        Err(Failure::Fatal(FetchError::RetryBudget))
                    }
                    other => other,
                }
            },
        )
        .await
        .map_err(|err| match err {
            RetryError::GaveUp { attempts } => FetchError::Throttled { attempts },
            RetryError::Fatal(err) => err,
        })
    }

    /// Takes one retry from the run budget, if any is left.
    fn take_retry(&self) -> bool {
        let left = self.retries_left.get();
        if left == 0 {
            return false;
        }
        self.retries_left.set(left - 1);
        true
    }

    async fn attempt(&self, url: &str, body: Body) -> Result<Vec<u8>, Failure<FetchError>> {
        // A request that did not complete (connection reset, timeout) is
        // retried like a throttled one: the request is safe to replay.
        let (accept, limit) = match body {
            Body::Json => ("application/json", MAX_PAGE_BODY),
            Body::Raw(limit) => ("*/*", limit),
        };
        let resp = self
            .http
            .get(url)
            .bearer_auth(self.access_token.reveal())
            .header(reqwest::header::ACCEPT, accept)
            .header(
                "Prefer",
                format!(
                    "odata.maxpagesize={PAGE_SIZE}, {}",
                    crate::graph_actions::IMMUTABLE_IDS
                ),
            )
            .send()
            .await
            .map_err(|_| Failure::Throttled { retry_after: None })?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(throttle::parse_retry_after);
        let ok = resp.status().is_success();
        let limit = if ok { limit } else { MAX_ERROR_BODY };
        let bytes = read_capped(resp, limit).await;
        classify(status, retry_after, bytes)
    }
}

/// What an answer is expected to hold.
#[derive(Debug, Clone, Copy)]
enum Body {
    /// A JSON page, capped at [`MAX_PAGE_BODY`].
    Json,
    /// Raw bytes, capped at this many.
    Raw(usize),
}

impl<S: Sleeper, T: TokenSource> PageSource for GraphSource<S, T> {
    async fn fetch(&mut self, url: &str) -> Result<Value, FetchError> {
        if !url.starts_with(GRAPH_ORIGIN) {
            return Err(FetchError::ForeignUrl);
        }
        self.fetch_unchecked(url).await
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
/// follows none, so a 3xx never sends the token anywhere. A 2xx whose body
/// was cut off by the network is retried; an oversized one is not.
fn classify(
    status: u16,
    retry_after: Option<std::time::Duration>,
    body: Result<Vec<u8>, FetchError>,
) -> Result<Vec<u8>, Failure<FetchError>> {
    if throttle::is_retryable(status) {
        return Err(Failure::Throttled { retry_after });
    }
    if !(200..300).contains(&status) {
        let code = body.ok().and_then(|bytes| error_code(&bytes));
        return Err(Failure::Fatal(FetchError::Http { status, code }));
    }
    body.map_err(|err| match err {
        FetchError::Network => Failure::Throttled { retry_after: None },
        other => Failure::Fatal(other),
    })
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
                "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages/delta?$select=from,toRecipients,subject,receivedDateTime,isRead,flag,inferenceClassification"
            )
        );
        for bad in ["", "Inbox", "inbox/../../users", "inbox?x=1", "AAMkAD"] {
            assert_eq!(initial_url(bad), None, "{bad}");
        }
        let id = "AQMkADAwATM0MDAAMS1iNTcwLWI2NTEtMDACLTAwCgAuAAAD";
        assert!(folder_id_url(id).is_some_and(|url| is_delta_link(&url)));
        for bad in [
            "AAMkAD",
            "AQMkADAwATM0MDAAMS1iNTcwLWI2NTEt/../users",
            "inbox",
        ] {
            assert_eq!(folder_id_url(bad), None, "{bad}");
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
            Secret::from("token"),
            RetryPolicy::default(),
            throttle::TokioSleeper,
            NoRefresh,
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
        // The body is handed back as is; JSON is parsed by the caller.
        assert!(matches!(
            classify(200, None, Ok(b"raw mime".to_vec())),
            Ok(bytes) if bytes == b"raw mime"
        ));
        assert!(matches!(
            classify(200, None, Err(FetchError::TooLarge)),
            Err(Failure::Fatal(FetchError::TooLarge))
        ));
        // A body cut off by the network is worth another try.
        assert!(matches!(
            classify(200, None, Err(FetchError::Network)),
            Err(Failure::Throttled { retry_after: None })
        ));
        assert!(matches!(
            classify(200, None, Ok(br#"{"value":[]}"#.to_vec())),
            Ok(bytes) if bytes.starts_with(b"{")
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

    #[test]
    fn delta_link_accepts_mail_folder_delta_queries() {
        let id = "AQMkADAwATM0MDAAMS1iNTcwLWI2NTEtMDACLTAwCgAuAAAD-_x%3D";
        for good in [
            link("x=1"),
            format!("{GRAPH_ORIGIN}v1.0/me/mailFolders/{id}/messages/delta?$deltatoken=a%2Fb"),
            format!(
                "{GRAPH_ORIGIN}v1.0/me/MAILFOLDERS('inbox')/messages/microsoft.graph.delta()?$skiptoken=z"
            ),
            format!("{GRAPH_ORIGIN}v1.0/me/mailFolders/inbox/messages/delta()"),
            initial_url("inbox").unwrap_or_default(),
        ] {
            assert!(is_delta_link(&good), "{good}");
        }
    }

    #[test]
    fn delta_link_refuses_other_resources() {
        let base = format!("{GRAPH_ORIGIN}v1.0/me/mailFolders");
        for bad in [
            String::new(),
            "HTTPS://GRAPH.MICROSOFT.COM/v1.0/me/mailFolders/inbox/messages/delta".to_owned(),
            "https://evil.example/v1.0/me/mailFolders/inbox/messages/delta".to_owned(),
            format!("{GRAPH_ORIGIN}v1.0/me/messages/delta"),
            format!("{GRAPH_ORIGIN}beta/me/mailFolders/inbox/messages/delta"),
            format!("{GRAPH_ORIGIN}v1.0/users/x/mailFolders/inbox/messages/delta"),
            format!("{base}/inbox/messages"),
            format!("{base}/inbox/messages/m1"),
            format!("{base}/inbox/childFolders/delta"),
            format!("{base}//messages/delta"),
            format!("{base}/a/b/messages/delta"),
            format!("{base}/../messages/delta"),
            format!("{base}/in%2Fbox/messages/delta"),
            format!("{base}/in%2ebox/messages/delta"),
            format!("{base}/inbox%/messages/delta"),
            format!("{base}('inbox/messages/delta"),
            format!("{base}/inbox/messages/delta/extra"),
            format!("{base}/inbox/messages/delta?x=1#frag"),
            format!("{base}/inbox/messages/delta?x=a b"),
            format!("{base}/inbox/messages/delta?x=\\"),
            format!("{base}/inbox/messages/d\u{e9}lta"),
            format!("{base}/{}/messages/delta", "a".repeat(MAX_FOLDER_ID + 1)),
        ] {
            assert!(!is_delta_link(&bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn saved_link_to_another_resource_starts_over() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("ghost", "inbox"))?;
        cache.set_delta_link("inbox", &format!("{GRAPH_ORIGIN}v1.0/me/messages?x=1"))?;
        let mut source = Script::new(vec![Ok(page(&[], None, Some("delta=1")))]);
        sync_folder(&mut cache, "inbox", &mut source).await?;
        assert_eq!(source.asked, vec![initial_url("inbox").unwrap_or_default()]);
        assert!(cache.message("ghost")?.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn page_link_to_another_resource_is_refused_and_not_saved() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        cache.set_delta_link("inbox", &link("delta=1"))?;
        let mut body = page(&["m1"], None, None);
        body["@odata.nextLink"] = json!(format!("{GRAPH_ORIGIN}v1.0/me/messages?skip=1"));
        let mut source = Script::new(vec![Ok(body)]);
        let result = sync_folder(&mut cache, "inbox", &mut source).await;
        assert_eq!(result, Err(SyncError::UnexpectedLink));
        assert_eq!(cache.delta_link("inbox")?, Some(link("delta=1")));
        assert!(cache.message("m1")?.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn repeated_link_stops_the_run() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        let mut source = Script::new(vec![
            Ok(page(&["m1"], Some("skip=1"), None)),
            Ok(page(&["m2"], Some("skip=1"), None)),
            Ok(page(&["m3"], None, Some("delta=1"))),
        ]);
        let result = sync_folder(&mut cache, "inbox", &mut source).await;
        assert_eq!(result, Err(SyncError::Stuck));
        assert_eq!(source.asked.len(), 2);
        // What was applied is kept, so the next run resumes.
        assert!(cache.message("m2")?.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn past_deadline_fetches_nothing() {
        let mut cache = MemoryCache::new();
        let mut source = Script::new(vec![Ok(page(&[], None, Some("delta=1")))]);
        let result = sync_folder_until(&mut cache, "inbox", &mut source, Instant::now()).await;
        assert_eq!(result, Err(SyncError::OutOfTime));
        assert!(source.asked.is_empty());
    }

    #[tokio::test]
    async fn future_deadline_lets_the_sync_finish() -> Result<(), SyncError> {
        let mut cache = MemoryCache::new();
        let mut source = Script::new(vec![Ok(page(&["m1"], None, Some("delta=1")))]);
        let deadline = Instant::now() + Duration::from_secs(60);
        let stats = sync_folder_until(&mut cache, "inbox", &mut source, deadline).await?;
        assert_eq!(stats.upserts, 1);
        Ok(())
    }

    /// A source whose fetch never ends, like one stuck in long waits.
    struct Hang;

    impl PageSource for Hang {
        async fn fetch(&mut self, _: &str) -> Result<Value, FetchError> {
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn deadline_cuts_a_fetch_that_hangs() {
        let mut cache = MemoryCache::new();
        let deadline = Instant::now() + Duration::from_millis(50);
        let result = sync_folder_until(&mut cache, "inbox", &mut Hang, deadline).await;
        assert_eq!(result, Err(SyncError::OutOfTime));
        assert_eq!(cache.delta_link("inbox"), Ok(None));
    }

    /// Sleeps for no time, so retry tests run instantly.
    struct NoSleep;

    impl Sleeper for NoSleep {
        fn sleep(&self, _: Duration) -> impl Future<Output = ()> {
            std::future::ready(())
        }
    }

    /// Hands out the given tokens, last first.
    struct Tokens(Vec<String>);

    impl TokenSource for Tokens {
        fn fresh_token(&mut self) -> impl Future<Output = Option<Secret>> {
            std::future::ready(self.0.pop().map(Secret::new))
        }
    }

    fn reply(status: &str, body: &str) -> Option<String> {
        Some(format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ))
    }

    type Served = tokio::task::JoinHandle<std::io::Result<Vec<String>>>;

    /// A one-connection-per-reply HTTP server on 127.0.0.1. `None` drops
    /// the connection unanswered. The handle yields the bearer tokens seen.
    async fn serve(replies: Vec<Option<String>>) -> std::io::Result<(String, Served)> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/delta", listener.local_addr()?);
        let handle = tokio::spawn(async move {
            let mut tokens = Vec::new();
            for answer in replies {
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
                let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
                if let Some(token) = text
                    .lines()
                    .find_map(|line| line.strip_prefix("authorization: bearer "))
                {
                    tokens.push(token.to_owned());
                }
                if let Some(answer) = answer {
                    stream.write_all(answer.as_bytes()).await?;
                    stream.shutdown().await?;
                }
            }
            Ok(tokens)
        });
        Ok((url, handle))
    }

    fn local_source<T: TokenSource>(tokens: T) -> Result<GraphSource<NoSleep, T>, reqwest::Error> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(GraphSource::new(
            http,
            Secret::from("old"),
            RetryPolicy::default(),
            NoSleep,
            tokens,
        ))
    }

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test]
    async fn token_is_renewed_once_on_401() -> TestResult {
        let (url, served) = serve(vec![
            reply("401 Unauthorized", "{}"),
            reply("200 OK", r#"{"value":[]}"#),
        ])
        .await?;
        let mut source = local_source(Tokens(vec!["new".to_owned()]))?;
        let body = source.fetch_unchecked(&url).await?;
        assert!(body["value"].is_array());
        assert_eq!(served.await??, vec!["old", "new"]);
        assert!(!format!("{source:?}").contains("new"));
        Ok(())
    }

    #[tokio::test]
    async fn failed_renewal_is_reported() -> TestResult {
        let (url, served) = serve(vec![reply("401 Unauthorized", "{}")]).await?;
        let mut source = local_source(NoRefresh)?;
        assert_eq!(
            source.fetch_unchecked(&url).await,
            Err(FetchError::TokenRefresh)
        );
        served.await??;
        Ok(())
    }

    #[tokio::test]
    async fn renewed_token_rejected_again_ends_the_fetch() -> TestResult {
        let (url, served) = serve(vec![
            reply("401 Unauthorized", "{}"),
            reply("401 Unauthorized", "{}"),
        ])
        .await?;
        let mut source = local_source(Tokens(vec!["new".to_owned()]))?;
        assert!(matches!(
            source.fetch_unchecked(&url).await,
            Err(FetchError::Http { status: 401, .. })
        ));
        assert_eq!(served.await??.len(), 2);
        Ok(())
    }

    #[tokio::test]
    async fn dropped_connection_is_retried() -> TestResult {
        let (url, served) = serve(vec![None, reply("200 OK", r#"{"value":[]}"#)]).await?;
        let mut source = local_source(NoRefresh)?;
        assert!(source.fetch_unchecked(&url).await.is_ok());
        served.await??;
        assert_eq!(source.retries_left.get(), RETRY_BUDGET - 1);
        Ok(())
    }

    #[tokio::test]
    async fn spent_retry_budget_stops_retrying() -> TestResult {
        let (url, served) = serve(vec![reply("503 Service Unavailable", "{}")]).await?;
        let mut source = local_source(NoRefresh)?;
        source.retries_left.set(0);
        assert_eq!(
            source.fetch_unchecked(&url).await,
            Err(FetchError::RetryBudget)
        );
        assert_eq!(served.await??.len(), 1);
        Ok(())
    }
}
