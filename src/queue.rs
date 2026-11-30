//! Queue of mailbox actions, with undo (ADR 0009).
//!
//! An action is applied to the local cache at once, then sent to Graph in
//! order, one at a time. Every action keeps what is needed to reverse it.
//! "Delete" is a move to Deleted Items: TriMail never deletes for good.

use std::future::Future;

use crate::cache::{CacheError, MailCache, MessageMeta};
use crate::throttle::{Failure, RetryError, RetryPolicy, Sleeper, run_with_retry};

/// One change to a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Moves a message to another folder.
    Move {
        /// Message id.
        id: String,
        /// Folder the message was in.
        from: String,
        /// Destination folder.
        to: String,
    },
    /// Marks a message read or unread.
    SetRead {
        /// Message id.
        id: String,
        /// New read state.
        read: bool,
        /// Read state before the action.
        was: bool,
    },
    /// Sets or clears the follow-up flag.
    SetFlag {
        /// Message id.
        id: String,
        /// New flag state.
        flagged: bool,
        /// Flag state before the action.
        was: bool,
    },
}

impl Action {
    /// Id of the message this action changes.
    #[must_use]
    pub fn message_id(&self) -> &str {
        match self {
            Self::Move { id, .. } | Self::SetRead { id, .. } | Self::SetFlag { id, .. } => id,
        }
    }

    /// Short name of the action type, safe to log (no mail content).
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Move { .. } => "move",
            Self::SetRead { .. } => "set_read",
            Self::SetFlag { .. } => "set_flag",
        }
    }

    /// The action that puts things back as they were.
    #[must_use]
    pub fn inverse(&self) -> Self {
        match self {
            Self::Move { id, from, to } => Self::Move {
                id: id.clone(),
                from: to.clone(),
                to: from.clone(),
            },
            Self::SetRead { id, read, was } => Self::SetRead {
                id: id.clone(),
                read: *was,
                was: *read,
            },
            Self::SetFlag { id, flagged, was } => Self::SetFlag {
                id: id.clone(),
                flagged: *was,
                was: *flagged,
            },
        }
    }

    /// Whether `message` is in the state this action leads to.
    #[must_use]
    pub fn is_applied_to(&self, message: &MessageMeta) -> bool {
        match self {
            Self::Move { to, .. } => message.folder_id == *to,
            Self::SetRead { read, .. } => message.is_read == *read,
            Self::SetFlag { flagged, .. } => message.flagged == *flagged,
        }
    }

    fn change(&self, message: &mut MessageMeta) {
        match self {
            Self::Move { to, .. } => message.folder_id.clone_from(to),
            Self::SetRead { read, .. } => message.is_read = *read,
            Self::SetFlag { flagged, .. } => message.flagged = *flagged,
        }
    }

    /// Applies the action to the cached copy of the message.
    ///
    /// A message missing from the cache is left alone: the next sync
    /// brings the online state anyway.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the backend fails.
    pub fn apply_local<C: MailCache + ?Sized>(&self, cache: &mut C) -> Result<(), CacheError> {
        if let Some(mut message) = cache.message(self.message_id())? {
            self.change(&mut message);
            cache.upsert_message(message)?;
        }
        Ok(())
    }
}

/// An action waiting in the queue, or already accepted by Graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedAction {
    /// Sequence number, increasing in queue order.
    pub seq: u64,
    /// The action itself.
    pub action: Action,
    /// Whether Graph accepted it.
    pub sent: bool,
}

/// Queues an action and shows it in the cache at once.
///
/// The action is stored before the cache changes, so a crash in between
/// leaves an action that the next sync will reconcile, never a lost one.
///
/// # Errors
///
/// [`CacheError::Storage`] when the backend fails.
pub fn enqueue<C: MailCache + ?Sized>(cache: &mut C, action: Action) -> Result<u64, CacheError> {
    let seq = cache.push_action(action.clone())?;
    action.apply_local(cache)?;
    Ok(seq)
}

/// What [`undo`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undone {
    /// The action had not left yet: it was taken out of the queue.
    Withdrawn,
    /// The action was already online: its inverse was queued under `seq`.
    Reversed {
        /// Sequence number of the inverse action.
        seq: u64,
    },
    /// The action was already online and a later change replaced its
    /// result: nothing was done, so that later change is kept.
    Superseded,
}

/// Undoes a queued action.
///
/// The cache is only put back when the message is still in the state the
/// action left it in; a later action on the same message wins.
///
/// # Errors
///
/// [`CacheError::UnknownAction`] for an unknown sequence number,
/// [`CacheError::Storage`] when the backend fails.
pub fn undo<C: MailCache + ?Sized>(cache: &mut C, seq: u64) -> Result<Undone, CacheError> {
    let queued = cache
        .actions()?
        .into_iter()
        .find(|queued| queued.seq == seq)
        .ok_or(CacheError::UnknownAction(seq))?;
    let inverse = queued.action.inverse();
    if queued.sent {
        // Graph moves only take a destination, so sending the inverse of an
        // outdated action would also undo every later one: refuse instead.
        let still_applied = cache
            .message(queued.action.message_id())?
            .is_some_and(|message| queued.action.is_applied_to(&message));
        if !still_applied {
            return Ok(Undone::Superseded);
        }
        let new_seq = enqueue(cache, inverse)?;
        // Forget the original so the same action cannot be undone twice.
        cache.remove_action(seq)?;
        return Ok(Undone::Reversed { seq: new_seq });
    }
    cache.remove_action(seq)?;
    let still_applied = cache
        .message(queued.action.message_id())?
        .is_some_and(|message| queued.action.is_applied_to(&message));
    if still_applied {
        inverse.apply_local(cache)?;
    }
    Ok(Undone::Withdrawn)
}

/// Removes every action Graph already accepted.
///
/// # Errors
///
/// [`CacheError::Storage`] when the backend fails.
pub fn forget_sent<C: MailCache + ?Sized>(cache: &mut C) -> Result<usize, CacheError> {
    let sent: Vec<u64> = cache
        .actions()?
        .into_iter()
        .filter(|queued| queued.sent)
        .map(|queued| queued.seq)
        .collect();
    for seq in &sent {
        cache.remove_action(*seq)?;
    }
    Ok(sent.len())
}

/// Why Graph did not take an action, once throttling is ruled out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendError {
    /// Graph refused it for good (400, 404): the action is dropped.
    Rejected {
        /// HTTP status.
        status: u16,
    },
    /// Network down or unexpected answer: the action stays queued.
    Unavailable {
        /// HTTP status, when there was an answer.
        status: Option<u16>,
    },
}

/// Something that sends one action to the mailbox. Real code wraps Graph.
///
/// Token refresh on 401 belongs to the implementation (ADR 0009).
pub trait ActionSender {
    /// Sends one action.
    fn send(&self, action: &Action) -> impl Future<Output = Result<(), Failure<SendError>>>;
}

/// Why [`drain`] stopped before the end of the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Still throttled after every allowed attempt.
    GaveUp {
        /// Action that stays queued.
        seq: u64,
        /// Attempts made.
        attempts: u32,
    },
    /// Graph unreachable or answering oddly.
    Unavailable {
        /// Action that stays queued.
        seq: u64,
        /// HTTP status, when there was an answer.
        status: Option<u16>,
    },
}

/// An action Graph refused, dropped from the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    /// Its sequence number.
    pub seq: u64,
    /// Its type, as given by [`Action::kind`].
    pub kind: &'static str,
    /// HTTP status Graph answered.
    pub status: u16,
}

/// What one [`drain`] run did. Holds no mail content, so it can be logged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrainReport {
    /// Actions Graph accepted.
    pub sent: Vec<u64>,
    /// Actions Graph refused; the next sync corrects the cache.
    pub dropped: Vec<Dropped>,
    /// Set when the run stopped early; later actions were not tried.
    pub stopped: Option<Stop>,
}

/// Sends pending actions in order, one at a time.
///
/// Throttling is retried by `policy`. When an action cannot go through for
/// now, draining stops so that later actions never overtake it.
///
/// # Errors
///
/// [`CacheError`] when the cache fails; the queue then stays as it was for
/// the actions not yet handled.
pub async fn drain<C, T, S, J>(
    cache: &mut C,
    sender: &T,
    policy: &RetryPolicy,
    sleeper: &S,
    mut jitter: J,
) -> Result<DrainReport, CacheError>
where
    C: MailCache + ?Sized,
    T: ActionSender,
    S: Sleeper,
    J: FnMut() -> f64,
{
    let mut report = DrainReport::default();
    let pending: Vec<QueuedAction> = cache
        .actions()?
        .into_iter()
        .filter(|queued| !queued.sent)
        .collect();
    for queued in pending {
        let outcome =
            run_with_retry(policy, sleeper, &mut jitter, || sender.send(&queued.action)).await;
        match outcome {
            Ok(()) => {
                cache.mark_sent(queued.seq)?;
                report.sent.push(queued.seq);
            }
            Err(RetryError::Fatal(SendError::Rejected { status })) => {
                cache.remove_action(queued.seq)?;
                report.dropped.push(Dropped {
                    seq: queued.seq,
                    kind: queued.action.kind(),
                    status,
                });
            }
            Err(RetryError::Fatal(SendError::Unavailable { status })) => {
                report.stopped = Some(Stop::Unavailable {
                    seq: queued.seq,
                    status,
                });
                break;
            }
            Err(RetryError::GaveUp { attempts }) => {
                report.stopped = Some(Stop::GaveUp {
                    seq: queued.seq,
                    attempts,
                });
                break;
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::MemoryCache;
    use crate::cache::tests::meta;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::time::Duration;

    fn mv(id: &str, from: &str, to: &str) -> Action {
        Action::Move {
            id: id.to_owned(),
            from: from.to_owned(),
            to: to.to_owned(),
        }
    }

    fn read(id: &str) -> Action {
        Action::SetRead {
            id: id.to_owned(),
            read: true,
            was: false,
        }
    }

    #[derive(Default)]
    struct NoSleep;

    impl Sleeper for NoSleep {
        fn sleep(&self, _duration: Duration) -> impl Future<Output = ()> {
            std::future::ready(())
        }
    }

    /// Answers from a script, then succeeds; records what it was asked.
    #[derive(Default)]
    struct ScriptedSender {
        script: RefCell<VecDeque<Result<(), Failure<SendError>>>>,
        seen: RefCell<Vec<&'static str>>,
    }

    impl ScriptedSender {
        fn new(script: Vec<Result<(), Failure<SendError>>>) -> Self {
            Self {
                script: RefCell::new(script.into()),
                seen: RefCell::default(),
            }
        }
    }

    impl ActionSender for ScriptedSender {
        fn send(&self, action: &Action) -> impl Future<Output = Result<(), Failure<SendError>>> {
            self.seen.borrow_mut().push(action.kind());
            let next = self.script.borrow_mut().pop_front().unwrap_or(Ok(()));
            std::future::ready(next)
        }
    }

    #[test]
    fn inverse_of_inverse_is_identity() {
        for action in [
            mv("m1", "inbox", "archive"),
            read("m1"),
            Action::SetFlag {
                id: "m1".to_owned(),
                flagged: true,
                was: false,
            },
        ] {
            assert_eq!(action.inverse().inverse(), action);
            assert_ne!(action.inverse(), action);
        }
    }

    #[test]
    fn enqueue_shows_the_change_locally() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("m1", "inbox"))?;
        enqueue(&mut cache, mv("m1", "inbox", "archive"))?;
        enqueue(&mut cache, read("m1"))?;
        let message = cache.message("m1")?;
        assert_eq!(
            message.as_ref().map(|m| m.folder_id.as_str()),
            Some("archive")
        );
        assert_eq!(message.map(|m| m.is_read), Some(true));
        assert_eq!(cache.actions()?.len(), 2);
        Ok(())
    }

    #[test]
    fn enqueue_on_unknown_message_only_queues() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        enqueue(&mut cache, read("ghost"))?;
        assert_eq!(cache.message("ghost")?, None);
        assert_eq!(cache.actions()?.len(), 1);
        Ok(())
    }

    #[test]
    fn undo_pending_action_withdraws_and_restores() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("m1", "inbox"))?;
        let seq = enqueue(&mut cache, mv("m1", "inbox", "archive"))?;
        assert_eq!(undo(&mut cache, seq)?, Undone::Withdrawn);
        assert!(cache.actions()?.is_empty());
        assert_eq!(cache.message("m1")?, Some(meta("m1", "inbox")));
        Ok(())
    }

    #[test]
    fn undo_does_not_override_a_later_action() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("m1", "inbox"))?;
        let first = enqueue(&mut cache, mv("m1", "inbox", "archive"))?;
        enqueue(&mut cache, mv("m1", "archive", "receipts"))?;
        undo(&mut cache, first)?;
        assert_eq!(
            cache.message("m1")?.map(|m| m.folder_id),
            Some("receipts".to_owned())
        );
        Ok(())
    }

    #[test]
    fn undo_sent_action_queues_the_inverse_once() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("m1", "inbox"))?;
        let seq = enqueue(&mut cache, mv("m1", "inbox", "archive"))?;
        cache.mark_sent(seq)?;
        let Undone::Reversed { seq: inverse } = undo(&mut cache, seq)? else {
            return Err(CacheError::Storage("expected a reversal".to_owned()));
        };
        let queued = cache.actions()?;
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].seq, inverse);
        assert_eq!(queued[0].action, mv("m1", "archive", "inbox"));
        assert!(!queued[0].sent);
        assert_eq!(cache.message("m1")?, Some(meta("m1", "inbox")));
        assert_eq!(undo(&mut cache, seq), Err(CacheError::UnknownAction(seq)));
        Ok(())
    }

    #[test]
    fn undo_sent_action_does_not_override_a_later_one() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        cache.upsert_message(meta("m1", "inbox"))?;
        let first = enqueue(&mut cache, mv("m1", "inbox", "archive"))?;
        let second = enqueue(&mut cache, mv("m1", "archive", "receipts"))?;
        cache.mark_sent(first)?;
        cache.mark_sent(second)?;
        assert_eq!(undo(&mut cache, first)?, Undone::Superseded);
        assert_eq!(cache.actions()?.len(), 2);
        assert_eq!(
            cache.message("m1")?.map(|m| m.folder_id),
            Some("receipts".to_owned())
        );
        Ok(())
    }

    #[test]
    fn forget_sent_keeps_pending_actions() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        let sent = enqueue(&mut cache, read("m1"))?;
        enqueue(&mut cache, read("m2"))?;
        cache.mark_sent(sent)?;
        assert_eq!(forget_sent(&mut cache)?, 1);
        assert_eq!(cache.actions()?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn drain_sends_in_order_and_marks_sent() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        let a = enqueue(&mut cache, mv("m1", "inbox", "archive"))?;
        let b = enqueue(&mut cache, read("m2"))?;
        let sender = ScriptedSender::new(vec![
            Err(Failure::Throttled {
                retry_after: Some(Duration::from_secs(3)),
            }),
            Ok(()),
        ]);
        let report = drain(
            &mut cache,
            &sender,
            &RetryPolicy::default(),
            &NoSleep,
            || 0.5,
        )
        .await?;
        assert_eq!(report.sent, vec![a, b]);
        assert!(report.dropped.is_empty());
        assert_eq!(report.stopped, None);
        assert_eq!(*sender.seen.borrow(), vec!["move", "move", "set_read"]);
        assert!(cache.actions()?.iter().all(|queued| queued.sent));
        Ok(())
    }

    #[tokio::test]
    async fn drain_drops_rejected_and_continues() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        let a = enqueue(&mut cache, read("gone"))?;
        let b = enqueue(&mut cache, read("m2"))?;
        let sender = ScriptedSender::new(vec![Err(Failure::Fatal(SendError::Rejected {
            status: 404,
        }))]);
        let report = drain(
            &mut cache,
            &sender,
            &RetryPolicy::default(),
            &NoSleep,
            || 0.5,
        )
        .await?;
        assert_eq!(
            report.dropped,
            vec![Dropped {
                seq: a,
                kind: "set_read",
                status: 404
            }]
        );
        assert_eq!(report.sent, vec![b]);
        assert_eq!(cache.actions()?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn drain_stops_when_graph_is_unavailable() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        let a = enqueue(&mut cache, read("m1"))?;
        enqueue(&mut cache, read("m2"))?;
        let sender = ScriptedSender::new(vec![Err(Failure::Fatal(SendError::Unavailable {
            status: Some(500),
        }))]);
        let report = drain(
            &mut cache,
            &sender,
            &RetryPolicy::default(),
            &NoSleep,
            || 0.5,
        )
        .await?;
        assert_eq!(
            report.stopped,
            Some(Stop::Unavailable {
                seq: a,
                status: Some(500)
            })
        );
        assert!(report.sent.is_empty());
        assert_eq!(sender.seen.borrow().len(), 1);
        assert!(cache.actions()?.iter().all(|queued| !queued.sent));
        Ok(())
    }

    #[tokio::test]
    async fn drain_keeps_action_when_throttling_never_ends() -> Result<(), CacheError> {
        let mut cache = MemoryCache::new();
        let a = enqueue(&mut cache, read("m1"))?;
        let policy = RetryPolicy {
            max_attempts: 2,
            ..RetryPolicy::default()
        };
        let throttled = || Err(Failure::Throttled { retry_after: None });
        let sender = ScriptedSender::new(vec![throttled(), throttled()]);
        let report = drain(&mut cache, &sender, &policy, &NoSleep, || 0.5).await?;
        assert_eq!(
            report.stopped,
            Some(Stop::GaveUp {
                seq: a,
                attempts: 2
            })
        );
        assert_eq!(cache.actions()?.len(), 1);
        Ok(())
    }
}
