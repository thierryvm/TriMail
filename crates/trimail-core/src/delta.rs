//! Applies Microsoft Graph delta pages to the local cache (ADR 0008).
//!
//! The network call lives elsewhere; this module only turns one JSON page
//! of `/me/mailFolders/{id}/messages/delta` into cache changes, and keeps
//! the resume link so an interrupted sync starts again where it stopped.

use serde_json::Value;
use thiserror::Error;

use crate::cache::{CacheError, MailCache, MessageMeta};

/// Only links on this origin are followed or stored.
///
/// A page that points elsewhere could make TriMail send its token to
/// another host, so it is refused.
pub const GRAPH_ORIGIN: &str = "https://graph.microsoft.com/";

/// One change found in a delta page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The message is new or changed in this folder.
    Upsert(MessageMeta),
    /// The message was deleted or moved out of this folder.
    Removed(String),
}

/// Where the sync goes after this page.
///
/// `Debug` hides the link, which carries the sync state token.
#[derive(Clone, PartialEq, Eq)]
pub enum Next {
    /// More pages follow: fetch this `@odata.nextLink`.
    Page(String),
    /// Last page: keep this `@odata.deltaLink` for the next sync.
    Done(String),
}

impl std::fmt::Debug for Next {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Page(_) => f.write_str("Page(<redacted>)"),
            Self::Done(_) => f.write_str("Done(<redacted>)"),
        }
    }
}

/// One parsed delta page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaPage {
    /// Changes, in the order Graph sent them.
    pub changes: Vec<Change>,
    /// The link to follow or keep.
    pub next: Next,
}

/// Why a delta page could not be used.
///
/// Messages never carry the link itself nor any mail content.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DeltaError {
    /// The page does not have the expected shape.
    #[error("malformed delta page")]
    Malformed,
    /// The page has neither `@odata.nextLink` nor `@odata.deltaLink`.
    #[error("delta page without next or delta link")]
    NoLink,
    /// A link points outside Microsoft Graph.
    #[error("delta link outside Microsoft Graph refused")]
    ForeignLink,
    /// The cache failed while applying the page.
    #[error(transparent)]
    Cache(#[from] CacheError),
}

/// Parses one delta page for `folder_id`.
///
/// Assumes the request used `$select` for `from`, `subject`,
/// `receivedDateTime`, `isRead` and `flag`; missing fields become `None`
/// or `false`.
///
/// # Errors
///
/// [`DeltaError::Malformed`] when `value` is missing or an item has no id,
/// [`DeltaError::NoLink`] without a link, [`DeltaError::ForeignLink`] when a
/// link leaves Microsoft Graph.
pub fn parse_page(page: &Value, folder_id: &str) -> Result<DeltaPage, DeltaError> {
    let items = page
        .get("value")
        .and_then(Value::as_array)
        .ok_or(DeltaError::Malformed)?;
    let changes = items
        .iter()
        .map(|item| parse_item(item, folder_id))
        .collect::<Result<Vec<_>, _>>()?;
    let next = if let Some(link) = link(page, "@odata.nextLink")? {
        Next::Page(link)
    } else if let Some(link) = link(page, "@odata.deltaLink")? {
        Next::Done(link)
    } else {
        return Err(DeltaError::NoLink);
    };
    Ok(DeltaPage { changes, next })
}

fn link(page: &Value, key: &str) -> Result<Option<String>, DeltaError> {
    match page.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(link)) if link.starts_with(GRAPH_ORIGIN) => Ok(Some(link.clone())),
        Some(Value::String(_)) => Err(DeltaError::ForeignLink),
        Some(_) => Err(DeltaError::Malformed),
    }
}

/// Recipients kept per message: enough to learn who Thierry writes to,
/// without storing whole mailing lists.
const MAX_RECIPIENTS: usize = 20;

fn text(item: &Value, key: &str) -> Option<String> {
    item.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn parse_item(item: &Value, folder_id: &str) -> Result<Change, DeltaError> {
    let id = text(item, "id").ok_or(DeltaError::Malformed)?;
    if item.get("@removed").is_some() {
        return Ok(Change::Removed(id));
    }
    let from = item
        .pointer("/from/emailAddress/address")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let from_name = item
        .pointer("/from/emailAddress/name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let to = item
        .get("toRecipients")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|r| r.pointer("/emailAddress/address").and_then(Value::as_str))
                .take(MAX_RECIPIENTS)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let other = item.get("inferenceClassification").and_then(Value::as_str) == Some("other");
    let flagged = item.pointer("/flag/flagStatus").and_then(Value::as_str) == Some("flagged");
    Ok(Change::Upsert(MessageMeta {
        id,
        folder_id: folder_id.to_owned(),
        from,
        from_name,
        to,
        other,
        subject: text(item, "subject"),
        received: text(item, "receivedDateTime"),
        is_read: item.get("isRead").and_then(Value::as_bool).unwrap_or(false),
        flagged,
    }))
}

/// Applies a parsed page to the cache, then saves its link as resume point.
///
/// A removal only drops the message when the cache still has it in this
/// folder: a message moved elsewhere may already have been seen there.
///
/// # Errors
///
/// [`DeltaError::Cache`] when the cache fails.
pub fn apply_page<C: MailCache + ?Sized>(
    cache: &mut C,
    folder_id: &str,
    page: &DeltaPage,
) -> Result<(), DeltaError> {
    for change in &page.changes {
        match change {
            Change::Upsert(message) => cache.upsert_message(message.clone())?,
            Change::Removed(id) => {
                let here = cache
                    .message(id)?
                    .is_some_and(|message| message.folder_id == folder_id);
                if here {
                    cache.remove_message(id)?;
                }
            }
        }
    }
    let link = match &page.next {
        Next::Page(link) | Next::Done(link) => link,
    };
    cache.set_delta_link(folder_id, link)?;
    Ok(())
}

/// Whether a Graph error means the delta token is dead and the folder
/// must be cleared and synced again from scratch.
#[must_use]
pub fn needs_full_resync(status: u16, error_code: Option<&str>) -> bool {
    status == 410 || error_code == Some("syncStateNotFound")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::MemoryCache;
    use crate::cache::tests::meta;
    use serde_json::json;

    const NEXT: &str =
        "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages/delta?$skiptoken=a";
    const DONE: &str =
        "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages/delta?$deltatoken=b";

    #[test]
    fn parses_messages_and_removals() -> Result<(), DeltaError> {
        let page = json!({
            "value": [
                {
                    "id": "m1",
                    "subject": "Hello",
                    "receivedDateTime": "2026-11-30T08:00:00Z",
                    "isRead": true,
                    "from": { "emailAddress": { "address": "a@example.com", "name": "Alice" } },
                    "toRecipients": [
                        { "emailAddress": { "address": "me@example.com" } },
                        { "emailAddress": { "name": "no address" } }
                    ],
                    "inferenceClassification": "other",
                    "flag": { "flagStatus": "flagged" }
                },
                { "id": "m2" },
                { "id": "m3", "@removed": { "reason": "deleted" } }
            ],
            "@odata.nextLink": NEXT
        });
        let parsed = parse_page(&page, "inbox")?;
        assert_eq!(parsed.next, Next::Page(NEXT.to_owned()));
        assert_eq!(parsed.changes.len(), 3);
        let Change::Upsert(first) = &parsed.changes[0] else {
            return Err(DeltaError::Malformed);
        };
        assert_eq!(first.from.as_deref(), Some("a@example.com"));
        assert_eq!(first.from_name.as_deref(), Some("Alice"));
        assert_eq!(first.to, vec!["me@example.com".to_owned()]);
        assert!(first.other);
        assert!(first.is_read && first.flagged);
        let Change::Upsert(second) = &parsed.changes[1] else {
            return Err(DeltaError::Malformed);
        };
        assert!(!second.is_read && !second.flagged && second.subject.is_none());
        assert_eq!(parsed.changes[2], Change::Removed("m3".to_owned()));
        Ok(())
    }

    #[test]
    fn rejects_bad_pages() {
        assert_eq!(
            parse_page(&json!({ "@odata.deltaLink": DONE }), "inbox"),
            Err(DeltaError::Malformed)
        );
        assert_eq!(
            parse_page(
                &json!({ "value": [{ "subject": "no id" }], "@odata.deltaLink": DONE }),
                "inbox"
            ),
            Err(DeltaError::Malformed)
        );
        assert_eq!(
            parse_page(&json!({ "value": [] }), "inbox"),
            Err(DeltaError::NoLink)
        );
        for foreign in [
            "https://evil.example/v1.0/delta",
            "https://graph.microsoft.com.evil.example/x",
            "http://graph.microsoft.com/v1.0/x",
        ] {
            assert_eq!(
                parse_page(&json!({ "value": [], "@odata.nextLink": foreign }), "inbox"),
                Err(DeltaError::ForeignLink),
                "{foreign}"
            );
        }
    }

    #[test]
    fn debug_hides_links_and_mail_content() {
        let page = DeltaPage {
            changes: vec![Change::Upsert(meta("m1", "inbox"))],
            next: Next::Done(DONE.to_owned()),
        };
        let printed = format!("{page:?}");
        assert!(!printed.contains("deltatoken"), "{printed}");
        assert!(!printed.contains('@'), "{printed}");
    }

    #[test]
    fn foreign_error_does_not_leak_the_link() {
        let message = DeltaError::ForeignLink.to_string();
        assert!(!message.contains("evil"));
    }

    #[test]
    fn apply_upserts_removes_and_keeps_the_link() -> Result<(), DeltaError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("old", "inbox"))?;
        cache.upsert_message(meta("moved", "archive"))?;
        let page = DeltaPage {
            changes: vec![
                Change::Upsert(meta("new", "inbox")),
                Change::Removed("old".to_owned()),
                Change::Removed("moved".to_owned()),
                Change::Removed("unknown".to_owned()),
            ],
            next: Next::Done(DONE.to_owned()),
        };
        apply_page(&mut cache, "inbox", &page)?;
        assert!(cache.message("new")?.is_some());
        assert!(cache.message("old")?.is_none());
        // Already seen in its new folder: left alone.
        assert!(cache.message("moved")?.is_some());
        assert_eq!(cache.delta_link("inbox")?.as_deref(), Some(DONE));
        Ok(())
    }

    #[test]
    fn resync_triggers() {
        assert!(needs_full_resync(410, None));
        assert!(needs_full_resync(400, Some("syncStateNotFound")));
        assert!(!needs_full_resync(404, None));
        assert!(!needs_full_resync(400, Some("other")));
    }
}
