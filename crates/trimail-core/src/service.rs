//! What the desktop app does, in one place: sign in, read the whole
//! mailbox, analyse it, apply the plan, undo it.
//!
//! The app only calls these functions; it never sees a token (ADR 0003).
//! Every message for Thierry is in French.

use std::path::PathBuf;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::accounts::{self, Account, AccountList, AccountsError};
use crate::analysis::{self, Destination, Plan, Rule};
use crate::auth::{self, AuthError};
use crate::cache::{CacheError, MailCache};
use crate::folders::{self, FolderError, MailFolder};
use crate::graph_actions::GraphActions;
use crate::queue::{self, Action, Stop, Undone};
use crate::secret::Secret;
use crate::sqlite_cache::{self, SqliteCache};
use crate::store::{KeyringStore, StoreError, TokenStore};
use crate::sync::{self, GraphSource, SyncError, TokenSource};
use crate::throttle::{self, Failure, RetryPolicy, TokioSleeper};
use crate::{CLIENT_ID_ENV, ClientId};

/// Provider name of Microsoft accounts (ADR 0006).
pub const PROVIDER_GRAPH: &str = "graph";

const RULES_FILE: &str = "rules.json";
const HISTORY_FILE: &str = "history.json";
const MAX_FILE_LEN: u64 = 4 * 1024 * 1024;

/// Folders never read by the analysis: drafts and the bin say nothing
/// about how Thierry files his mail.
const SKIPPED: [&str; 2] = ["drafts", "deleteditems"];

/// What went wrong, worded for Thierry.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// The Entra client id is missing.
    #[error("TriMail n'est pas configuré : la variable {CLIENT_ID_ENV} est absente ou invalide")]
    Config,
    /// Sign-in failed.
    #[error("connexion impossible : {0}")]
    Auth(#[from] AuthError),
    /// Keyring failure.
    #[error("trousseau Windows : {0}")]
    Store(#[from] StoreError),
    /// Account list failure.
    #[error(transparent)]
    Accounts(#[from] AccountsError),
    /// No such account.
    #[error("compte introuvable ; reconnecte-toi")]
    UnknownAccount,
    /// The keyring has no token for the account.
    #[error("la session a expiré ; reconnecte-toi")]
    NotLoggedIn,
    /// Local cache failure.
    #[error("cache local : {0}")]
    Cache(#[from] CacheError),
    /// No cache location.
    #[error("impossible de trouver le dossier des données de TriMail")]
    CachePath,
    /// Sync failure.
    #[error(
        "lecture de la boîte interrompue ({0}) ; relance, elle reprendra où elle s'est arrêtée"
    )]
    Sync(#[from] SyncError),
    /// Folder listing failure.
    #[error("lecture des dossiers impossible ({0})")]
    Folders(#[from] FolderError),
    /// Outlook refused or could not be reached while applying.
    #[error(
        "Outlook ne répond pas pour l'instant ; ce qui reste à faire est gardé et repartira au prochain essai"
    )]
    Unavailable,
    /// A folder could not be created.
    #[error("impossible de créer le dossier « {0} »")]
    FolderCreate(String),
    /// Rules or history file failure.
    #[error("fichier de réglages illisible ({0})")]
    Settings(String),
}

impl Serialize for ServiceError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// Progress of a long operation, for the progress bar.
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    /// What is happening, in French.
    pub step: String,
    /// Done so far.
    pub done: usize,
    /// Total, when known.
    pub total: usize,
}

/// Groups of the plan Thierry kept, and the optional clean-up he ticked.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Selection {
    /// Sender addresses whose moves are applied.
    pub senders: Vec<String>,
    /// Also move the old promotions to Deleted Items.
    pub cleanup: bool,
}

/// One applied plan, kept so it can be undone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Batch {
    /// When it was applied (Unix seconds).
    pub at: u64,
    /// Messages moved.
    pub moved: usize,
    /// Queue sequence numbers, in order.
    pub seqs: Vec<u64>,
}

/// What applying a plan did.
#[derive(Debug, Clone, Serialize)]
pub struct Applied {
    /// Messages Outlook moved.
    pub moved: usize,
    /// Messages Outlook refused (already moved or deleted elsewhere).
    pub skipped: usize,
    /// Folders created.
    pub created: Vec<String>,
    /// Actions still waiting (Outlook unavailable): they go next time.
    pub waiting: usize,
}

/// Entry point of every operation.
#[derive(Debug)]
pub struct Service {
    client_id: ClientId,
    list: AccountList,
    store: KeyringStore,
}

impl Service {
    /// The service for this user, reading the client id from the
    /// environment.
    ///
    /// # Errors
    ///
    /// [`ServiceError::Config`] without a client id, or an account-list error.
    pub fn open() -> Result<Self, ServiceError> {
        let raw = std::env::var(CLIENT_ID_ENV).unwrap_or_default();
        let client_id = ClientId::parse(&raw).map_err(|_| ServiceError::Config)?;
        Ok(Self {
            client_id,
            list: AccountList::open_default()?,
            store: KeyringStore,
        })
    }

    fn settings_path(&self, name: &str) -> Result<PathBuf, ServiceError> {
        self.list
            .path()
            .parent()
            .map(|dir| dir.join(name))
            .ok_or(ServiceError::CachePath)
    }

    /// Connected Microsoft accounts.
    ///
    /// # Errors
    ///
    /// When the account list cannot be read.
    pub fn accounts(&self) -> Result<Vec<Account>, ServiceError> {
        Ok(self
            .list
            .load()?
            .into_iter()
            .filter(|a| a.provider == PROVIDER_GRAPH)
            .collect())
    }

    fn account(&self, id: &str) -> Result<Account, ServiceError> {
        self.accounts()?
            .into_iter()
            .find(|a| a.id == id)
            .ok_or(ServiceError::UnknownAccount)
    }

    /// Signs in through the browser and records the account.
    ///
    /// # Errors
    ///
    /// When the sign-in fails or the account cannot be saved.
    pub async fn login(&self, label: Option<&str>) -> Result<Account, ServiceError> {
        let label = accounts::validate_label(label)?;
        let tokens = auth::login_pkce(&self.client_id, |url| {
            let _ = auth::open_browser(url);
        })
        .await?;
        let previous = self.store.load(&tokens.account_id)?;
        self.store
            .save(&tokens.account_id, tokens.refresh_token.reveal())?;
        let account = Account {
            provider: PROVIDER_GRAPH.to_owned(),
            id: tokens.account_id.clone(),
            label,
        };
        if let Err(err) = self.list.upsert(account.clone()) {
            let _ = match previous {
                Some(token) => self.store.save(&tokens.account_id, token.reveal()),
                None => self.store.delete(&tokens.account_id),
            };
            return Err(err.into());
        }
        Ok(account)
    }

    async fn access_token(&self, account: &Account) -> Result<Secret, ServiceError> {
        fresh_token(&self.client_id, &self.store, account).await
    }

    fn cache(account: &Account) -> Result<SqliteCache, ServiceError> {
        let path = sqlite_cache::default_cache_path(PROVIDER_GRAPH, &account.id)
            .ok_or(ServiceError::CachePath)?;
        Ok(SqliteCache::open(&path)?)
    }

    /// Reads the whole mailbox into the local cache: the folder tree, then
    /// every folder's mail (only what changed since last time).
    ///
    /// # Errors
    ///
    /// When Graph or the cache fails; the next run resumes.
    pub async fn refresh(
        &self,
        account_id: &str,
        mut progress: impl FnMut(Progress),
    ) -> Result<Vec<MailFolder>, ServiceError> {
        let account = self.account(account_id)?;
        let mut cache = Self::cache(&account)?;
        let token = self.access_token(&account).await?;
        let mut source = GraphSource::new(
            auth::http_client()?,
            token,
            RetryPolicy::default(),
            TokioSleeper,
            Renewer {
                client_id: &self.client_id,
                store: &self.store,
                account: &account,
            },
        );
        progress(Progress {
            step: "Lecture des dossiers".to_owned(),
            done: 0,
            total: 0,
        });
        let tree = folders::list_all(&mut source).await?;
        let to_read: Vec<&MailFolder> = tree
            .iter()
            .filter(|f| {
                f.well_known
                    .as_deref()
                    .is_none_or(|w| !SKIPPED.contains(&w))
            })
            .collect();
        let deadline = Instant::now() + sync::RUN_TIME_BUDGET;
        for (done, folder) in to_read.iter().enumerate() {
            progress(Progress {
                step: format!("Lecture de « {} »", folder.name),
                done,
                total: to_read.len(),
            });
            // Well-known folders are synced by name, like the CLI does, so
            // both share one delta state.
            let key = folder
                .well_known
                .clone()
                .unwrap_or_else(|| folder.id.clone());
            sync::sync_folder_until(&mut cache, &key, &mut source, deadline).await?;
        }
        progress(Progress {
            step: "Lecture terminée".to_owned(),
            done: to_read.len(),
            total: to_read.len(),
        });
        Ok(tree)
    }

    /// Analyses the cached mailbox and proposes a plan.
    ///
    /// # Errors
    ///
    /// When the cache or the rules cannot be read.
    pub fn plan(
        &self,
        account_id: &str,
        tree: &[MailFolder],
        today: &str,
    ) -> Result<Plan, ServiceError> {
        let account = self.account(account_id)?;
        let cache = Self::cache(&account)?;
        let messages = cache.all_messages()?;
        Ok(analysis::analyse(&messages, tree, &self.rules()?, today))
    }

    /// Thierry's rules, oldest first.
    ///
    /// # Errors
    ///
    /// When the rules file is unreadable.
    pub fn rules(&self) -> Result<Vec<Rule>, ServiceError> {
        read_json(&self.settings_path(RULES_FILE)?)
    }

    /// Adds a rule, replacing any rule for the same sender.
    ///
    /// # Errors
    ///
    /// When the rule is empty or the file cannot be written.
    pub fn add_rule(&self, rule: Rule) -> Result<Vec<Rule>, ServiceError> {
        let sender = rule.sender.trim().to_lowercase();
        if sender.len() < 3 || sender.len() > 320 || sender.chars().any(char::is_control) {
            return Err(ServiceError::Settings("expéditeur invalide".to_owned()));
        }
        let mut rules = self.rules()?;
        rules.retain(|r| r.sender.to_lowercase() != sender);
        rules.push(Rule {
            sender,
            target: rule.target,
        });
        write_json(&self.settings_path(RULES_FILE)?, &rules)?;
        Ok(rules)
    }

    /// Removes the rule for `sender`.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn remove_rule(&self, sender: &str) -> Result<Vec<Rule>, ServiceError> {
        let sender = sender.trim().to_lowercase();
        let mut rules = self.rules()?;
        rules.retain(|r| r.sender.to_lowercase() != sender);
        write_json(&self.settings_path(RULES_FILE)?, &rules)?;
        Ok(rules)
    }

    /// Applied plans, oldest first.
    ///
    /// # Errors
    ///
    /// When the history file is unreadable.
    pub fn history(&self) -> Result<Vec<Batch>, ServiceError> {
        read_json(&self.settings_path(HISTORY_FILE)?)
    }

    /// Applies the kept part of `plan`: creates the folders, queues the
    /// moves, sends them to Outlook. Nothing is ever deleted for good.
    ///
    /// # Errors
    ///
    /// When the cache, a folder creation or the history file fails.
    pub async fn apply(
        &self,
        account_id: &str,
        plan: &Plan,
        selection: &Selection,
        tree: &[MailFolder],
        mut progress: impl FnMut(Progress),
    ) -> Result<Applied, ServiceError> {
        let account = self.account(account_id)?;
        let mut cache = Self::cache(&account)?;
        let token = self.access_token(&account).await?;
        let sender = GraphActions::new(auth::http_client()?, token);
        let kept: Vec<&analysis::SenderGroup> = plan
            .groups
            .iter()
            .filter(|g| !g.moves.is_empty() && selection.senders.contains(&g.address))
            .collect();

        // 1. Folders.
        let mut created = Vec::new();
        let mut ids: Vec<(String, String)> = Vec::new();
        for group in &kept {
            let Some(dest) = &group.destination else {
                continue;
            };
            if ids.iter().any(|(name, _)| name == dest.name()) {
                continue;
            }
            let id = match dest {
                Destination::Existing { id, .. } => id.clone(),
                Destination::New { name } => {
                    progress(Progress {
                        step: format!("Création du dossier « {name} »"),
                        done: 0,
                        total: 0,
                    });
                    let id = self.create_or_find(&sender, name, tree).await?;
                    created.push(name.clone());
                    id
                }
            };
            ids.push((dest.name().to_owned(), id));
        }

        // 2. Queue the moves (the cache follows at once).
        let mut seqs = Vec::new();
        for group in &kept {
            let Some(dest) = &group.destination else {
                continue;
            };
            let Some((_, to)) = ids.iter().find(|(name, _)| name == dest.name()) else {
                continue;
            };
            for planned in &group.moves {
                seqs.push(queue::enqueue(
                    &mut cache,
                    Action::Move {
                        id: planned.id.clone(),
                        from: planned.from_folder.clone(),
                        to: to.clone(),
                    },
                )?);
            }
        }
        if selection.cleanup {
            for planned in &plan.optional_cleanup {
                seqs.push(queue::enqueue(
                    &mut cache,
                    Action::Move {
                        id: planned.id.clone(),
                        from: planned.from_folder.clone(),
                        to: "deleteditems".to_owned(),
                    },
                )?);
            }
        }

        // 3. Send.
        let total = seqs.len();
        let report = self
            .send_queue(&mut cache, &sender, total, &mut progress)
            .await?;
        let mut history = self.history()?;
        history.push(Batch {
            at: unix_now(),
            moved: report.0,
            seqs,
        });
        write_json(&self.settings_path(HISTORY_FILE)?, &history)?;
        Ok(Applied {
            moved: report.0,
            skipped: report.1,
            created,
            waiting: report.2,
        })
    }

    /// Sends every pending action, reporting progress. Returns (sent,
    /// dropped, still waiting).
    async fn send_queue(
        &self,
        cache: &mut SqliteCache,
        sender: &GraphActions,
        total: usize,
        progress: &mut impl FnMut(Progress),
    ) -> Result<(usize, usize, usize), ServiceError> {
        let mut sent = 0;
        let mut dropped = 0;
        // Drained in slices so the bar moves.
        loop {
            let pending: Vec<_> = cache.actions()?.into_iter().filter(|a| !a.sent).collect();
            if pending.is_empty() {
                return Ok((sent, dropped, 0));
            }
            progress(Progress {
                step: "Rangement dans Outlook".to_owned(),
                done: sent + dropped,
                total: total.max(sent + dropped + pending.len()),
            });
            let slice = Slice {
                inner: sender,
                left: std::cell::Cell::new(25),
                exhausted: std::cell::Cell::new(false),
            };
            let report = queue::drain(
                cache,
                &slice,
                &RetryPolicy::default(),
                &TokioSleeper,
                throttle::clock_jitter,
            )
            .await?;
            sent += report.sent.len();
            dropped += report.dropped.len();
            match report.stopped {
                None => {}
                Some(Stop::Unavailable { .. }) if slice.exhausted.get() => {}
                Some(_) => {
                    let waiting = cache.actions()?.iter().filter(|a| !a.sent).count();
                    return Ok((sent, dropped, waiting));
                }
            }
        }
    }

    /// Undoes an applied plan, newest move first.
    ///
    /// # Errors
    ///
    /// When the cache fails.
    pub async fn undo(&self, account_id: &str, at: u64) -> Result<Applied, ServiceError> {
        let account = self.account(account_id)?;
        let mut cache = Self::cache(&account)?;
        let mut history = self.history()?;
        let Some(index) = history.iter().position(|b| b.at == at) else {
            return Err(ServiceError::Settings("rangement introuvable".to_owned()));
        };
        let batch = history.remove(index);
        let mut queued = 0;
        for seq in batch.seqs.iter().rev() {
            match queue::undo(&mut cache, *seq) {
                Ok(Undone::Reversed { .. } | Undone::Withdrawn) => queued += 1,
                Ok(Undone::Superseded) | Err(CacheError::UnknownAction(_)) => {}
                Err(err) => return Err(err.into()),
            }
        }
        let token = self.access_token(&account).await?;
        let sender = GraphActions::new(auth::http_client()?, token);
        let (sent, dropped, waiting) = self
            .send_queue(&mut cache, &sender, queued, &mut |_| {})
            .await?;
        write_json(&self.settings_path(HISTORY_FILE)?, &history)?;
        Ok(Applied {
            moved: sent,
            skipped: dropped,
            created: Vec::new(),
            waiting,
        })
    }

    async fn create_or_find(
        &self,
        sender: &GraphActions,
        name: &str,
        tree: &[MailFolder],
    ) -> Result<String, ServiceError> {
        let policy = RetryPolicy::default();
        let outcome =
            throttle::run_with_retry(&policy, &TokioSleeper, throttle::clock_jitter, || {
                sender.create_folder(name)
            })
            .await;
        match outcome {
            Ok(id) => Ok(id),
            Err(throttle::RetryError::Fatal(queue::SendError::Rejected { status: 409 })) => tree
                .iter()
                .find(|f| f.parent_id.is_some() && f.name.eq_ignore_ascii_case(name))
                .map(|f| f.id.clone())
                .ok_or_else(|| ServiceError::FolderCreate(name.to_owned())),
            Err(_) => Err(ServiceError::FolderCreate(name.to_owned())),
        }
    }
}

/// Lets [`queue::drain`] send at most `left` actions, then reports the
/// rest as unavailable so the caller can update the progress bar.
struct Slice<'a> {
    inner: &'a GraphActions,
    left: std::cell::Cell<u32>,
    /// Set when this slice, not Outlook, stopped the drain.
    exhausted: std::cell::Cell<bool>,
}

impl queue::ActionSender for Slice<'_> {
    async fn send(&self, action: &Action) -> Result<(), Failure<queue::SendError>> {
        let left = self.left.get();
        if left == 0 {
            self.exhausted.set(true);
            return Err(Failure::Fatal(queue::SendError::Unavailable {
                status: None,
            }));
        }
        self.left.set(left - 1);
        self.inner.send(action).await
    }
}

async fn fresh_token(
    client_id: &ClientId,
    store: &impl TokenStore,
    account: &Account,
) -> Result<Secret, ServiceError> {
    let refresh_token = store.load(&account.id)?.ok_or(ServiceError::NotLoggedIn)?;
    let refreshed = auth::refresh(client_id, &refresh_token).await?;
    if let Some(rotated) = &refreshed.refresh_token {
        store.save(&account.id, rotated.reveal())?;
    }
    Ok(refreshed.access_token)
}

struct Renewer<'a, S> {
    client_id: &'a ClientId,
    store: &'a S,
    account: &'a Account,
}

impl<S: TokenStore> TokenSource for Renewer<'_, S> {
    async fn fresh_token(&mut self) -> Option<Secret> {
        fresh_token(self.client_id, self.store, self.account)
            .await
            .ok()
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn read_json<T: serde::de::DeserializeOwned + Default>(
    path: &std::path::Path,
) -> Result<T, ServiceError> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(err) => return Err(ServiceError::Settings(err.kind().to_string())),
    };
    if meta.len() > MAX_FILE_LEN {
        return Err(ServiceError::Settings("fichier trop grand".to_owned()));
    }
    let bytes = std::fs::read(path).map_err(|e| ServiceError::Settings(e.kind().to_string()))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| ServiceError::Settings("contenu invalide".to_owned()))
}

/// Writes through a temporary file then renames, so a crash never leaves
/// half a file.
fn write_json<T: Serialize>(path: &std::path::Path, value: &T) -> Result<(), ServiceError> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|_| ServiceError::Settings("écriture".to_owned()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| ServiceError::Settings(e.kind().to_string()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| ServiceError::Settings(e.kind().to_string()))?;
    std::fs::rename(&tmp, path).map_err(|e| ServiceError::Settings(e.kind().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() -> Result<(), ServiceError> {
        let dir = std::env::temp_dir().join(format!("trimail-svc-{}", unix_now()));
        let path = dir.join("rules.json");
        let rules: Vec<Rule> = read_json(&path)?;
        assert!(rules.is_empty());
        let rules = vec![Rule {
            sender: "@shop.be".to_owned(),
            target: analysis::Target::Keep,
        }];
        write_json(&path, &rules)?;
        let back: Vec<Rule> = read_json(&path)?;
        assert_eq!(back, rules);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn errors_serialize_as_french_text() {
        let text = serde_json::to_string(&ServiceError::NotLoggedIn).unwrap_or_default();
        assert!(text.contains("reconnecte-toi"));
    }
}
