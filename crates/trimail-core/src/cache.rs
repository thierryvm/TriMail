//! Local cache of mailbox metadata (ADR 0007).
//!
//! The online mailbox is the reference; this cache can be thrown away and
//! rebuilt by a full sync at any time. The only data that lives here first
//! is the queue of actions not yet sent (ADR 0009).
//!
//! The core talks to the [`MailCache`] trait. [`MemoryCache`] backs the
//! tests; [`crate::sqlite_cache::SqliteCache`] keeps it on disk.

use std::collections::BTreeMap;
use std::fmt;

use thiserror::Error;

use crate::queue::{Action, QueuedAction};

/// Metadata of one message. No body, no attachment.
///
/// `Debug` hides the sender and the subject so that a stray `{:?}` in a
/// log never writes mail content.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageMeta {
    /// Graph message id (immutable id when the mailbox supports it).
    pub id: String,
    /// Id of the folder that holds the message.
    pub folder_id: String,
    /// Sender address, when Graph gives one.
    pub from: Option<String>,
    /// Sender display name, when Graph gives one.
    pub from_name: Option<String>,
    /// Recipient addresses (`toRecipients`), used to learn who Thierry
    /// writes to from the sent items.
    pub to: Vec<String>,
    /// Outlook put the message in "Other" rather than "Focused".
    pub other: bool,
    /// Subject line, when Graph gives one.
    pub subject: Option<String>,
    /// `receivedDateTime` as sent by Graph (ISO 8601, UTC).
    pub received: Option<String>,
    /// Read state.
    pub is_read: bool,
    /// Follow-up flag set.
    pub flagged: bool,
}

fn redacted(value: Option<&String>) -> &'static str {
    if value.is_some() {
        "<redacted>"
    } else {
        "<none>"
    }
}

impl fmt::Debug for MessageMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MessageMeta")
            .field("id", &self.id)
            .field("folder_id", &self.folder_id)
            .field("from", &redacted(self.from.as_ref()))
            .field("from_name", &redacted(self.from_name.as_ref()))
            .field("to", &self.to.len())
            .field("other", &self.other)
            .field("subject", &redacted(self.subject.as_ref()))
            .field("received", &self.received)
            .field("is_read", &self.is_read)
            .field("flagged", &self.flagged)
            .finish()
    }
}

/// Why a cache operation failed.
///
/// Messages never carry mail content: only what went wrong in storage.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CacheError {
    /// The storage backend failed.
    #[error("cache storage error: {0}")]
    Storage(String),
    /// No queued action has this sequence number.
    #[error("no queued action #{0}")]
    UnknownAction(u64),
}

/// Storage for mailbox metadata, delta links and the action queue.
///
/// One cache holds one account (ADR 0006, ADR 0007).
pub trait MailCache {
    /// Inserts or replaces a message.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn upsert_message(&mut self, message: MessageMeta) -> Result<(), CacheError>;

    /// Removes a message; removing an unknown id is not an error.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn remove_message(&mut self, id: &str) -> Result<(), CacheError>;

    /// Looks a message up by id.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn message(&self, id: &str) -> Result<Option<MessageMeta>, CacheError>;

    /// Every cached message, in no particular order.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn all_messages(&self) -> Result<Vec<MessageMeta>, CacheError>;

    /// Number of messages cached in a folder.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn folder_len(&self, folder_id: &str) -> Result<usize, CacheError>;

    /// Removes every message of a folder and forgets its delta link.
    ///
    /// Used before a full resync of that folder (HTTP 410).
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn clear_folder(&mut self, folder_id: &str) -> Result<(), CacheError>;

    /// The saved delta link of a folder, if any.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn delta_link(&self, folder_id: &str) -> Result<Option<String>, CacheError>;

    /// Saves the delta link of a folder.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn set_delta_link(&mut self, folder_id: &str, link: &str) -> Result<(), CacheError>;

    /// Appends an action to the queue and returns its sequence number.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn push_action(&mut self, action: Action) -> Result<u64, CacheError>;

    /// Every queued action, oldest first, sent or not.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    fn actions(&self) -> Result<Vec<QueuedAction>, CacheError>;

    /// Marks a queued action as accepted by Graph.
    ///
    /// # Errors
    ///
    /// [`CacheError::UnknownAction`] for an unknown sequence number.
    fn mark_sent(&mut self, seq: u64) -> Result<(), CacheError>;

    /// Removes an action from the queue.
    ///
    /// # Errors
    ///
    /// [`CacheError::UnknownAction`] for an unknown sequence number.
    fn remove_action(&mut self, seq: u64) -> Result<(), CacheError>;
}

/// In-memory cache, for tests and for dry runs.
#[derive(Debug, Default)]
pub struct MemoryCache {
    messages: BTreeMap<String, MessageMeta>,
    delta_links: BTreeMap<String, String>,
    queue: Vec<QueuedAction>,
    next_seq: u64,
}

impl MemoryCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn queued_mut(&mut self, seq: u64) -> Result<&mut QueuedAction, CacheError> {
        self.queue
            .iter_mut()
            .find(|queued| queued.seq == seq)
            .ok_or(CacheError::UnknownAction(seq))
    }
}

impl MailCache for MemoryCache {
    fn upsert_message(&mut self, message: MessageMeta) -> Result<(), CacheError> {
        self.messages.insert(message.id.clone(), message);
        Ok(())
    }

    fn remove_message(&mut self, id: &str) -> Result<(), CacheError> {
        self.messages.remove(id);
        Ok(())
    }

    fn message(&self, id: &str) -> Result<Option<MessageMeta>, CacheError> {
        Ok(self.messages.get(id).cloned())
    }

    fn all_messages(&self) -> Result<Vec<MessageMeta>, CacheError> {
        Ok(self.messages.values().cloned().collect())
    }

    fn folder_len(&self, folder_id: &str) -> Result<usize, CacheError> {
        Ok(self
            .messages
            .values()
            .filter(|message| message.folder_id == folder_id)
            .count())
    }

    fn clear_folder(&mut self, folder_id: &str) -> Result<(), CacheError> {
        self.messages
            .retain(|_, message| message.folder_id != folder_id);
        self.delta_links.remove(folder_id);
        Ok(())
    }

    fn delta_link(&self, folder_id: &str) -> Result<Option<String>, CacheError> {
        Ok(self.delta_links.get(folder_id).cloned())
    }

    fn set_delta_link(&mut self, folder_id: &str, link: &str) -> Result<(), CacheError> {
        self.delta_links
            .insert(folder_id.to_owned(), link.to_owned());
        Ok(())
    }

    fn push_action(&mut self, action: Action) -> Result<u64, CacheError> {
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        self.queue.push(QueuedAction {
            seq,
            action,
            sent: false,
        });
        Ok(seq)
    }

    fn actions(&self) -> Result<Vec<QueuedAction>, CacheError> {
        Ok(self.queue.clone())
    }

    fn mark_sent(&mut self, seq: u64) -> Result<(), CacheError> {
        self.queued_mut(seq)?.sent = true;
        Ok(())
    }

    fn remove_action(&mut self, seq: u64) -> Result<(), CacheError> {
        let before = self.queue.len();
        self.queue.retain(|queued| queued.seq != seq);
        if self.queue.len() == before {
            return Err(CacheError::UnknownAction(seq));
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn meta(id: &str, folder: &str) -> MessageMeta {
        MessageMeta {
            id: id.to_owned(),
            folder_id: folder.to_owned(),
            from: Some("sender@example.com".to_owned()),
            from_name: Some("Sender".to_owned()),
            to: vec!["me@example.com".to_owned()],
            other: false,
            subject: Some("Hello".to_owned()),
            received: Some("2026-11-30T08:00:00Z".to_owned()),
            is_read: false,
            flagged: false,
        }
    }

    #[test]
    fn debug_hides_sender_and_subject() {
        let printed = format!("{:?}", meta("m1", "inbox"));
        assert!(!printed.contains('@'), "{printed}");
        assert!(!printed.contains("Hello"), "{printed}");
        assert!(printed.contains("m1"));
    }

    #[test]
    fn upsert_replaces_and_remove_is_idempotent() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("m1", "inbox"))?;
        let mut read = meta("m1", "inbox");
        read.is_read = true;
        cache.upsert_message(read.clone())?;
        assert_eq!(cache.message("m1")?, Some(read));
        assert_eq!(cache.folder_len("inbox")?, 1);
        cache.remove_message("m1")?;
        cache.remove_message("m1")?;
        assert_eq!(cache.message("m1")?, None);
        Ok(())
    }

    #[test]
    fn clear_folder_only_touches_that_folder() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("m1", "inbox"))?;
        cache.upsert_message(meta("m2", "archive"))?;
        cache.set_delta_link("inbox", "https://graph.microsoft.com/v1.0/a")?;
        cache.set_delta_link("archive", "https://graph.microsoft.com/v1.0/b")?;
        cache.clear_folder("inbox")?;
        assert_eq!(cache.folder_len("inbox")?, 0);
        assert_eq!(cache.folder_len("archive")?, 1);
        assert_eq!(cache.delta_link("inbox")?, None);
        assert!(cache.delta_link("archive")?.is_some());
        Ok(())
    }

    #[test]
    fn queue_keeps_order_and_rejects_unknown_seq() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        let first = cache.push_action(Action::SetRead {
            id: "m1".to_owned(),
            read: true,
            was: false,
        })?;
        let second = cache.push_action(Action::SetFlag {
            id: "m1".to_owned(),
            flagged: true,
            was: false,
        })?;
        assert!(first < second);
        cache.mark_sent(first)?;
        let queued = cache.actions()?;
        assert_eq!(queued.len(), 2);
        assert!(queued[0].sent);
        assert!(!queued[1].sent);
        assert_eq!(cache.mark_sent(99), Err(CacheError::UnknownAction(99)));
        assert_eq!(cache.remove_action(99), Err(CacheError::UnknownAction(99)));
        Ok(())
    }
}
