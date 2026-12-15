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
use crate::backup::{self, BackupProgress, BackupReport};
use crate::cache::{CacheError, MailCache};
use crate::folders::{self, FolderError, MailFolder};
use crate::graph_actions::{GraphActions, MailView, MessageText};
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
const SETTINGS_FILE: &str = "settings.json";
const BACKUPS_FILE: &str = "backups.json";
const ANALYSES_FILE: &str = "analyses.json";

/// Folder where "À jeter" puts mail. Only Thierry empties it: Outlook.com
/// may empty Deleted Items on its own, this one it leaves alone.
pub const QUARANTINE: &str = "TriMail – Quarantaine";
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
    /// No backup folder chosen, or no backup made yet.
    #[error(
        "fais d'abord une sauvegarde de ta boîte (Sauvegarde, dans la barre de gauche) : TriMail ne touche à rien sans elle"
    )]
    NoBackup,
    /// Backup failure.
    #[error(transparent)]
    Backup(#[from] backup::BackupError),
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

/// What Thierry ticked in the plan. The two steps are applied apart.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Selection {
    /// "À ranger": senders whose mail is filed in its folder.
    #[serde(default)]
    pub senders: Vec<String>,
    /// "À jeter": senders whose mail goes to the quarantine folder.
    #[serde(default)]
    pub trash: Vec<String>,
}

/// One applied plan, kept so it can be undone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Batch {
    /// When it was applied (Unix seconds).
    pub at: u64,
    /// `ranger` or `jeter`.
    #[serde(default)]
    pub kind: String,
    /// Messages moved.
    pub moved: usize,
    /// Queue sequence numbers, in order.
    pub seqs: Vec<u64>,
}

/// What applying a plan did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Applied {
    /// Messages Outlook moved.
    pub moved: usize,
    /// Messages Outlook refused (already moved or deleted elsewhere).
    pub skipped: usize,
    /// Folders created.
    pub created: Vec<String>,
    /// Actions still waiting (Outlook unavailable): they go next time.
    pub waiting: usize,
    /// Messages left alone because they are not in the backup yet.
    #[serde(default)]
    pub not_saved: usize,
}

/// One message in the quarantine screen.
#[derive(Debug, Clone, Serialize)]
pub struct QuarantineRow {
    /// Message id.
    pub id: String,
    /// Sender address.
    pub from: String,
    /// Sender name.
    pub from_name: Option<String>,
    /// Subject line.
    pub subject: String,
    /// `receivedDateTime`.
    pub received: String,
    /// Folder it was in before the quarantine.
    pub came_from: String,
}

/// Id of the quarantine folder, when it exists.
fn quarantine_id(tree: &[MailFolder]) -> Option<String> {
    tree.iter()
        .find(|f| f.parent_id.is_some() && f.well_known.is_none() && f.name == QUARANTINE)
        .or_else(|| tree.iter().find(|f| f.name == QUARANTINE))
        .map(|f| f.id.clone())
}

/// Where each quarantined message came from, from the action queue (the
/// newest move into the quarantine wins).
fn origins(
    cache: &SqliteCache,
    quarantine: &str,
) -> Result<std::collections::HashMap<String, String>, ServiceError> {
    let mut out = std::collections::HashMap::new();
    for queued in cache.actions()? {
        if let Action::Move { id, from, to } = queued.action
            && to == quarantine
        {
            out.insert(id, from);
        }
    }
    Ok(out)
}

/// Thierry's settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    /// Folder that holds the backups, chosen by Thierry.
    #[serde(default)]
    pub backup_dir: Option<PathBuf>,
}

/// The last backup of one account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupInfo {
    /// Account id.
    pub account: String,
    /// When it ended (Unix seconds).
    pub at: u64,
    /// Where it is.
    pub root: PathBuf,
    /// What it did.
    pub saved: usize,
    /// Messages that could not be saved.
    pub failed: usize,
    /// Folders not listed in full.
    pub incomplete_folders: usize,
    /// Messages in the backup.
    pub in_backup: usize,
}

/// The last analysis of one account, kept between two launches: the
/// folder tree it saw and when. The mail itself stays in the cache, which
/// the next analysis only tops up (delta); the mailbox remains the truth.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedAnalysis {
    /// Account id.
    pub account: String,
    /// When it ended (Unix seconds).
    pub at: u64,
    /// Mail that arrived since the analysis before it; `None` for a first
    /// reading.
    pub new_mails: Option<usize>,
    /// The folder tree, with Outlook's counts at that time.
    pub tree: Vec<MailFolder>,
}

/// An analysis ready to show: the tree, the plan and when it was read.
#[derive(Debug, Clone)]
pub struct Analysis {
    /// The folder tree.
    pub tree: Vec<MailFolder>,
    /// The plan, computed from the cache and today's rules.
    pub plan: Plan,
    /// When the mailbox was last read (Unix seconds).
    pub at: u64,
    /// Mail that arrived since the analysis before it.
    pub new_mails: Option<usize>,
}

/// The saved analysis of `account` in `path`, if any.
fn recall(path: &std::path::Path, account: &str) -> Result<Option<SavedAnalysis>, ServiceError> {
    let all: Vec<SavedAnalysis> = read_json(path)?;
    Ok(all.into_iter().find(|a| a.account == account))
}

/// Saves `saved` in `path`, replacing the one of the same account.
fn remember(path: &std::path::Path, saved: SavedAnalysis) -> Result<(), ServiceError> {
    let mut all: Vec<SavedAnalysis> = read_json(path)?;
    all.retain(|a| a.account != saved.account);
    all.push(saved);
    write_json(path, &all)
}

/// Mail in `after` whose id was not in `before`. Ids are immutable (ADR
/// 0011), so a mail moved to another folder is not counted as new.
fn count_new(
    before: &std::collections::HashSet<String>,
    after: &[crate::cache::MessageMeta],
) -> usize {
    after.iter().filter(|m| !before.contains(&m.id)).count()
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
        // The variable wins (developers, other Entra apps); the published
        // app carries the id it was built with. A client id is not a secret.
        let raw = std::env::var(CLIENT_ID_ENV)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| option_env!("TRIMAIL_CLIENT_ID").map(str::to_owned))
            .unwrap_or_default();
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

    /// Reads what changed in the mailbox since last time (delta), then
    /// analyses the whole cache and keeps the result for the next launch.
    ///
    /// # Errors
    ///
    /// When Graph, the cache or the saved-analysis file fails.
    pub async fn analyse(
        &self,
        account_id: &str,
        today: &str,
        progress: impl FnMut(Progress),
    ) -> Result<Analysis, ServiceError> {
        let account = self.account(account_id)?;
        let before: std::collections::HashSet<String> = Self::cache(&account)?
            .all_messages()?
            .into_iter()
            .map(|m| m.id)
            .collect();
        let tree = self.refresh(account_id, progress).await?;
        let after = Self::cache(&account)?.all_messages()?;
        let new_mails = (!before.is_empty()).then(|| count_new(&before, &after));
        let plan = analysis::analyse(&after, &tree, &self.rules()?, today);
        let at = unix_now();
        remember(
            &self.settings_path(ANALYSES_FILE)?,
            SavedAnalysis {
                account: account.id.clone(),
                at,
                new_mails,
                tree: tree.clone(),
            },
        )?;
        Ok(Analysis {
            tree,
            plan,
            at,
            new_mails,
        })
    }

    /// The last analysis, rebuilt offline from the cache: what the app shows
    /// at launch, before any new reading. `None` before a first analysis.
    ///
    /// # Errors
    ///
    /// When the cache or the saved-analysis file cannot be read.
    pub fn last_analysis(
        &self,
        account_id: &str,
        today: &str,
    ) -> Result<Option<Analysis>, ServiceError> {
        let account = self.account(account_id)?;
        let Some(saved) = recall(&self.settings_path(ANALYSES_FILE)?, &account.id)? else {
            return Ok(None);
        };
        let messages = Self::cache(&account)?.all_messages()?;
        if messages.is_empty() {
            // The cache was rebuilt (new schema): a fresh reading is needed.
            return Ok(None);
        }
        let plan = analysis::analyse(&messages, &saved.tree, &self.rules()?, today);
        Ok(Some(Analysis {
            tree: saved.tree,
            plan,
            at: saved.at,
            new_mails: saved.new_mails,
        }))
    }

    /// Keeps a newer folder tree (after a folder was created) for the next
    /// launch, without changing when the mailbox was read.
    ///
    /// # Errors
    ///
    /// When the saved-analysis file cannot be written.
    pub fn keep_tree(&self, account_id: &str, tree: &[MailFolder]) -> Result<(), ServiceError> {
        let path = self.settings_path(ANALYSES_FILE)?;
        if let Some(mut saved) = recall(&path, account_id)? {
            saved.tree = tree.to_vec();
            remember(&path, saved)?;
        }
        Ok(())
    }

    /// The folder tree only, with Outlook's counts: quick, for the
    /// "État de ma boîte" screen.
    ///
    /// # Errors
    ///
    /// When Graph cannot be read.
    pub async fn folder_tree(&self, account_id: &str) -> Result<Vec<MailFolder>, ServiceError> {
        let account = self.account(account_id)?;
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
        Ok(folders::list_all(&mut source).await?)
    }

    /// Folder where the backups of `account_id` go, when one is chosen.
    ///
    /// # Errors
    ///
    /// When the settings cannot be read.
    pub fn backup_location(&self, account_id: &str) -> Result<Option<PathBuf>, ServiceError> {
        let account = self.account(account_id)?;
        match self.backup_root(&account) {
            Ok(root) => Ok(Some(root)),
            Err(ServiceError::NoBackup) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// The mail in the quarantine folder, newest first.
    ///
    /// # Errors
    ///
    /// When the cache cannot be read.
    pub fn quarantine(
        &self,
        account_id: &str,
        tree: &[MailFolder],
    ) -> Result<Vec<QuarantineRow>, ServiceError> {
        let account = self.account(account_id)?;
        let cache = Self::cache(&account)?;
        let Some(folder) = quarantine_id(tree) else {
            return Ok(Vec::new());
        };
        let origins = origins(&cache, &folder)?;
        let mut rows: Vec<QuarantineRow> = cache
            .all_messages()?
            .into_iter()
            .filter(|m| m.folder_id == folder)
            .map(|m| QuarantineRow {
                from: m.from.clone().unwrap_or_default(),
                from_name: m.from_name.clone(),
                subject: m.subject.clone().unwrap_or_default(),
                received: m.received.clone().unwrap_or_default(),
                came_from: folder_name(origins.get(&m.id).map_or("inbox", String::as_str), tree),
                id: m.id,
            })
            .collect();
        rows.sort_by(|a, b| b.received.cmp(&a.received));
        Ok(rows)
    }

    /// Puts quarantined mail back where it came from (the inbox when
    /// TriMail does not know). `ids` empty means all of it.
    ///
    /// # Errors
    ///
    /// When the cache fails or Outlook cannot be reached.
    pub async fn release(
        &self,
        account_id: &str,
        tree: &[MailFolder],
        ids: &[String],
        progress: impl FnMut(Progress),
    ) -> Result<Applied, ServiceError> {
        let account = self.account(account_id)?;
        let cache = Self::cache(&account)?;
        let Some(folder) = quarantine_id(tree) else {
            return Ok(Applied::default());
        };
        let origins = origins(&cache, &folder)?;
        let moves: Vec<Action> = cache
            .all_messages()?
            .into_iter()
            .filter(|m| m.folder_id == folder && (ids.is_empty() || ids.contains(&m.id)))
            .map(|m| Action::Move {
                to: origins
                    .get(&m.id)
                    .cloned()
                    .unwrap_or_else(|| "inbox".to_owned()),
                from: folder.clone(),
                id: m.id,
            })
            .collect();
        drop(cache);
        self.run_moves(&account, moves, "remettre", progress).await
    }

    /// Empties the quarantine into Outlook's Deleted Items. TriMail deletes
    /// nothing itself, but Outlook may empty that folder on its own after a
    /// while: from then on only the `.eml` copy in the backup is left. Only
    /// mail that is in the backup is moved.
    ///
    /// # Errors
    ///
    /// Without a backup, or when the cache or Outlook fails.
    pub async fn empty_quarantine(
        &self,
        account_id: &str,
        tree: &[MailFolder],
        progress: impl FnMut(Progress),
    ) -> Result<Applied, ServiceError> {
        let account = self.account(account_id)?;
        let root = self.backup_root(&account)?;
        let saved = backup::saved_ids(&root)?;
        if saved.is_empty() {
            return Err(ServiceError::NoBackup);
        }
        let cache = Self::cache(&account)?;
        let Some(folder) = quarantine_id(tree) else {
            return Ok(Applied::default());
        };
        let mut not_saved = 0;
        let moves: Vec<Action> = cache
            .all_messages()?
            .into_iter()
            .filter(|m| m.folder_id == folder)
            .filter(|m| {
                let ok = saved.contains(&m.id);
                if !ok {
                    not_saved += 1;
                }
                ok
            })
            .map(|m| Action::Move {
                id: m.id,
                from: folder.clone(),
                to: "deleteditems".to_owned(),
            })
            .collect();
        drop(cache);
        let mut applied = self.run_moves(&account, moves, "vider", progress).await?;
        applied.not_saved = not_saved;
        Ok(applied)
    }

    /// Queues `moves`, sends them and records one history entry.
    async fn run_moves(
        &self,
        account: &Account,
        moves: Vec<Action>,
        kind: &str,
        mut progress: impl FnMut(Progress),
    ) -> Result<Applied, ServiceError> {
        if moves.is_empty() {
            return Ok(Applied::default());
        }
        let mut cache = Self::cache(account)?;
        let token = self.access_token(account).await?;
        let sender = GraphActions::new(auth::http_client()?, token);
        let mut seqs = Vec::new();
        for action in moves {
            seqs.push(queue::enqueue(&mut cache, action)?);
        }
        let total = seqs.len();
        let (moved, skipped, waiting) = self
            .send_queue(&mut cache, &sender, total, &mut progress)
            .await?;
        let mut history = self.history()?;
        history.push(Batch {
            at: unix_now(),
            kind: kind.to_owned(),
            moved,
            seqs,
        });
        write_json(&self.settings_path(HISTORY_FILE)?, &history)?;
        Ok(Applied {
            moved,
            skipped,
            created: Vec::new(),
            waiting,
            not_saved: 0,
        })
    }

    /// Thierry's settings.
    ///
    /// # Errors
    ///
    /// When the settings file is unreadable.
    pub fn settings(&self) -> Result<Settings, ServiceError> {
        read_json(&self.settings_path(SETTINGS_FILE)?)
    }

    /// Sets the backup folder after checking that TriMail can write there.
    ///
    /// # Errors
    ///
    /// When the folder is not an absolute, existing, writable directory.
    pub fn set_backup_dir(&self, dir: &std::path::Path) -> Result<Settings, ServiceError> {
        if !dir.is_absolute() || !dir.is_dir() {
            return Err(ServiceError::Settings("ce dossier n'existe pas".to_owned()));
        }
        let probe = dir.join(".trimail-test");
        std::fs::write(&probe, b"ok").map_err(|_| {
            ServiceError::Settings("TriMail ne peut pas écrire dans ce dossier".to_owned())
        })?;
        let _ = std::fs::remove_file(&probe);
        let mut settings = self.settings()?;
        settings.backup_dir = Some(dir.to_path_buf());
        write_json(&self.settings_path(SETTINGS_FILE)?, &settings)?;
        Ok(settings)
    }

    /// Backup folder of one account, inside the chosen folder.
    fn backup_root(&self, account: &Account) -> Result<PathBuf, ServiceError> {
        let dir = self.settings()?.backup_dir.ok_or(ServiceError::NoBackup)?;
        let name = backup::safe_name(&account.label, "Compte");
        Ok(dir.join("TriMail - Sauvegardes").join(name))
    }

    /// The last backup of `account_id`, if any.
    ///
    /// # Errors
    ///
    /// When the backups file is unreadable.
    pub fn backup_info(&self, account_id: &str) -> Result<Option<BackupInfo>, ServiceError> {
        let all: Vec<BackupInfo> = read_json(&self.settings_path(BACKUPS_FILE)?)?;
        Ok(all.into_iter().find(|b| b.account == account_id))
    }

    /// Saves every message of the mailbox as an `.eml` file in the backup
    /// folder. Changes nothing in the mailbox. A second run only adds what
    /// is new.
    ///
    /// # Errors
    ///
    /// When no backup folder is chosen, Graph cannot list the folders, or
    /// the backup folder cannot be written.
    pub async fn backup(
        &self,
        account_id: &str,
        mut progress: impl FnMut(BackupProgress),
    ) -> Result<BackupInfo, ServiceError> {
        let account = self.account(account_id)?;
        let root = self.backup_root(&account)?;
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
        progress(BackupProgress {
            folder: "Lecture des dossiers".to_owned(),
            done: 0,
            total: 0,
        });
        let tree = folders::list_all(&mut source).await?;
        let report: BackupReport = backup::run(&mut source, &tree, &root, progress).await?;
        let info = BackupInfo {
            account: account.id.clone(),
            at: unix_now(),
            root,
            saved: report.saved,
            failed: report.failed,
            incomplete_folders: report.incomplete_folders,
            in_backup: report.in_backup,
        };
        let path = self.settings_path(BACKUPS_FILE)?;
        let mut all: Vec<BackupInfo> = read_json(&path)?;
        all.retain(|b| b.account != account.id);
        all.push(info.clone());
        write_json(&path, &all)?;
        Ok(info)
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
        // Nothing moves without a backup, and only what the backup holds.
        let root = self.backup_root(&account)?;
        if self.backup_info(account_id)?.is_none() {
            return Err(ServiceError::NoBackup);
        }
        let saved = backup::saved_ids(&root)?;
        if saved.is_empty() {
            return Err(ServiceError::NoBackup);
        }
        let mut not_saved = 0;
        let mut in_backup = |id: &str| {
            let ok = saved.contains(id);
            if !ok {
                not_saved += 1;
            }
            ok
        };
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
            for planned in group.moves.iter().filter(|p| in_backup(&p.id)) {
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
        let trashed: Vec<&analysis::SenderGroup> = plan
            .groups
            .iter()
            .filter(|g| !g.cleanup.is_empty() && selection.trash.contains(&g.address))
            .collect();
        if !trashed.is_empty() {
            progress(Progress {
                step: format!("Préparation du dossier « {QUARANTINE} »"),
                done: 0,
                total: 0,
            });
            let quarantine = self.create_or_find(&sender, QUARANTINE, tree).await?;
            if !tree.iter().any(|f| f.id == quarantine) {
                created.push(QUARANTINE.to_owned());
            }
            for group in trashed {
                for planned in group.cleanup.iter().filter(|p| in_backup(&p.id)) {
                    seqs.push(queue::enqueue(
                        &mut cache,
                        Action::Move {
                            id: planned.id.clone(),
                            from: planned.from_folder.clone(),
                            to: quarantine.clone(),
                        },
                    )?);
                }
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
            kind: if kept.is_empty() { "jeter" } else { "ranger" }.to_owned(),
            moved: report.0,
            seqs,
        });
        write_json(&self.settings_path(HISTORY_FILE)?, &history)?;
        Ok(Applied {
            moved: report.0,
            skipped: report.1,
            created,
            waiting: report.2,
            not_saved,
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
            not_saved: 0,
        })
    }

    /// The cached mail of one sender, newest first, with what the plan
    /// does to each message.
    ///
    /// # Errors
    ///
    /// When the cache cannot be read.
    pub fn messages_of(
        &self,
        account_id: &str,
        sender: &str,
        plan: Option<&Plan>,
        tree: &[MailFolder],
    ) -> Result<Vec<MessageRow>, ServiceError> {
        let account = self.account(account_id)?;
        let cache = Self::cache(&account)?;
        let sender = sender.trim().to_lowercase();
        let group = plan.and_then(|p| p.groups.iter().find(|g| g.address == sender));
        let mut rows: Vec<MessageRow> = cache
            .all_messages()?
            .into_iter()
            .filter(|m| {
                m.from.as_deref().is_some_and(|f| {
                    let f = f.to_lowercase();
                    f == sender || analysis::group_key(&f) == sender
                })
            })
            .map(|m| {
                let planned = group.and_then(|g| plan_for(g, &m.id));
                MessageRow {
                    folder: folder_name(&m.folder_id, tree),
                    subject: m.subject.unwrap_or_default(),
                    received: m.received.unwrap_or_default(),
                    is_read: m.is_read,
                    flagged: m.flagged,
                    planned,
                    id: m.id,
                }
            })
            .collect();
        rows.sort_by(|a, b| b.received.cmp(&a.received));
        rows.truncate(MAX_ROWS);
        Ok(rows)
    }

    /// Opens one message as plain text, straight from Outlook.
    ///
    /// # Errors
    ///
    /// When Outlook cannot be reached or the message is gone.
    pub async fn open_message(
        &self,
        account_id: &str,
        message_id: &str,
    ) -> Result<MessageText, ServiceError> {
        let account = self.account(account_id)?;
        let token = self.access_token(&account).await?;
        let reader = GraphActions::new(auth::http_client()?, token);
        let policy = RetryPolicy::default();
        throttle::run_with_retry(&policy, &TokioSleeper, throttle::clock_jitter, || {
            reader.read_text(message_id)
        })
        .await
        .map_err(|_| ServiceError::Unavailable)
    }

    /// Fetches one message with its layout, cleaned for the reader
    /// (ADR 0015). Reading does not mark it as read.
    ///
    /// # Errors
    ///
    /// When the account is unknown, signed out, or Graph does not answer.
    pub async fn read_mail(
        &self,
        account_id: &str,
        message_id: &str,
    ) -> Result<MailView, ServiceError> {
        let account = self.account(account_id)?;
        let token = self.access_token(&account).await?;
        let reader = GraphActions::new(auth::http_client()?, token);
        let policy = RetryPolicy::default();
        throttle::run_with_retry(&policy, &TokioSleeper, throttle::clock_jitter, || {
            reader.read_mail(message_id)
        })
        .await
        .map_err(|_| ServiceError::Unavailable)
    }

    /// Writes the whole analysis, one line per message, to a CSV file
    /// that Excel opens, in Thierry's Documents folder. Returns its path.
    ///
    /// # Errors
    ///
    /// When the cache cannot be read or the file cannot be written.
    pub fn export_report(
        &self,
        account_id: &str,
        plan: &Plan,
        tree: &[MailFolder],
        today: &str,
    ) -> Result<PathBuf, ServiceError> {
        let account = self.account(account_id)?;
        let cache = Self::cache(&account)?;
        let groups: std::collections::HashMap<&str, &analysis::SenderGroup> = plan
            .groups
            .iter()
            .flat_map(|g| {
                // A domain group (`@apple.com`) holds many addresses.
                std::iter::once(g.address.as_str())
                    .chain(g.addresses.iter().map(String::as_str))
                    .map(move |a| (a, g))
            })
            .collect();
        let mut out = String::from("\u{feff}");
        out.push_str(
            "Expéditeur;Nom;Objet;Reçu le;Dossier actuel;Catégorie;Proposition;Raison\r\n",
        );
        let mut messages = cache.all_messages()?;
        messages.sort_by(|a, b| a.from.cmp(&b.from).then(b.received.cmp(&a.received)));
        for m in messages {
            let address = m.from.as_deref().unwrap_or_default().to_lowercase();
            let group = groups.get(address.as_str());
            let fields = [
                address.clone(),
                m.from_name.clone().unwrap_or_default(),
                m.subject.clone().unwrap_or_default(),
                m.received.clone().unwrap_or_default(),
                folder_name(&m.folder_id, tree),
                group
                    .map(|g| g.category.label().to_owned())
                    .unwrap_or_default(),
                group
                    .and_then(|g| plan_for(g, &m.id))
                    .unwrap_or_else(|| "Ne bouge pas".to_owned()),
                group.map(|g| g.reason.clone()).unwrap_or_default(),
            ];
            let line: Vec<String> = fields.iter().map(|f| csv_field(f)).collect();
            out.push_str(&line.join(";"));
            out.push_str("\r\n");
        }
        let dir = documents_dir().ok_or(ServiceError::CachePath)?;
        std::fs::create_dir_all(&dir).map_err(|e| ServiceError::Settings(e.kind().to_string()))?;
        let path = dir.join(format!("TriMail-rapport-{today}.csv"));
        std::fs::write(&path, out).map_err(|e| ServiceError::Settings(e.kind().to_string()))?;
        Ok(path)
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

/// Most rows returned by [`Service::messages_of`].
const MAX_ROWS: usize = 1000;

/// One message in the sender view.
#[derive(Debug, Clone, Serialize)]
pub struct MessageRow {
    /// Message id, to open it.
    pub id: String,
    /// Subject line.
    pub subject: String,
    /// `receivedDateTime`.
    pub received: String,
    /// Folder it is in now.
    pub folder: String,
    /// Read state.
    pub is_read: bool,
    /// Flagged.
    pub flagged: bool,
    /// What the plan does to it, in French; `None` when it stays.
    pub planned: Option<String>,
}

/// What the plan does to one message of `group`.
fn plan_for(group: &analysis::SenderGroup, id: &str) -> Option<String> {
    if group.cleanup.iter().any(|p| p.id == id) {
        return Some(format!("À jeter (vers « {QUARANTINE} »)"));
    }
    if group.moves.iter().any(|p| p.id == id) {
        return group
            .destination
            .as_ref()
            .map(|d| format!("Ranger dans « {} »", d.name()));
    }
    None
}

/// French name of a folder, from a well-known name or a Graph id.
fn folder_name(folder_id: &str, tree: &[MailFolder]) -> String {
    if let Some((_, name)) = sync::FOLDERS.iter().find(|(id, _)| *id == folder_id) {
        return (*name).to_owned();
    }
    tree.iter()
        .find(|f| f.id == folder_id)
        .map_or_else(|| "Autre dossier".to_owned(), |f| f.name.clone())
}

/// One CSV field, quoted when needed. A leading `=`, `+`, `-` or `@` is
/// neutralised so Excel never runs a subject line as a formula.
fn csv_field(value: &str) -> String {
    let clean: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let clean = if clean.starts_with(['=', '+', '-', '@']) {
        format!("'{clean}")
    } else {
        clean
    };
    if clean.contains([';', '"']) {
        format!("\"{}\"", clean.replace('"', "\"\""))
    } else {
        clean
    }
}

/// The user's Documents folder.
fn documents_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join("Documents"))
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

    fn folder(id: &str, name: &str, parent: Option<&str>, well_known: Option<&str>) -> MailFolder {
        MailFolder {
            id: id.to_owned(),
            name: name.to_owned(),
            parent_id: parent.map(str::to_owned),
            well_known: well_known.map(str::to_owned),
            total: 0,
            unread: 0,
        }
    }

    #[test]
    fn quarantine_remembers_where_mail_came_from() -> Result<(), ServiceError> {
        let tree = vec![
            folder("root", "Racine", None, None),
            folder("in", "Boîte de réception", Some("root"), Some("inbox")),
            folder("q", QUARANTINE, Some("root"), None),
        ];
        assert_eq!(quarantine_id(&tree).as_deref(), Some("q"));
        let mut cache = SqliteCache::open_in_memory()?;
        for (id, from) in [("m1", "in"), ("m2", "promo")] {
            cache.push_action(Action::Move {
                id: id.to_owned(),
                from: from.to_owned(),
                to: "q".to_owned(),
            })?;
        }
        // Put back, then quarantined again from elsewhere: the newest wins.
        cache.push_action(Action::Move {
            id: "m1".to_owned(),
            from: "q".to_owned(),
            to: "in".to_owned(),
        })?;
        cache.push_action(Action::Move {
            id: "m1".to_owned(),
            from: "other".to_owned(),
            to: "q".to_owned(),
        })?;
        let found = origins(&cache, "q")?;
        assert_eq!(found.get("m1").map(String::as_str), Some("other"));
        assert_eq!(found.get("m2").map(String::as_str), Some("promo"));
        assert!(quarantine_id(&tree[..2]).is_none());
        Ok(())
    }

    #[test]
    fn analysis_survives_a_restart() -> Result<(), ServiceError> {
        let dir = std::env::temp_dir().join(format!(
            "trimail-analyses-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let path = dir.join(ANALYSES_FILE);
        assert!(recall(&path, "a1")?.is_none());
        let tree = vec![folder("in", "Boîte de réception", None, Some("inbox"))];
        for (account, at) in [("a1", 10), ("a2", 20), ("a1", 30)] {
            remember(
                &path,
                SavedAnalysis {
                    account: account.to_owned(),
                    at,
                    new_mails: Some(3),
                    tree: tree.clone(),
                },
            )?;
        }
        let back = recall(&path, "a1")?.ok_or(ServiceError::CachePath)?;
        assert_eq!(back.at, 30);
        assert_eq!(back.tree, tree);
        assert_eq!(recall(&path, "a2")?.map(|a| a.at), Some(20));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn only_unseen_ids_count_as_new() {
        let before: std::collections::HashSet<String> =
            ["m1", "m2"].iter().map(|s| (*s).to_owned()).collect();
        // m1 moved to another folder: same immutable id, not new.
        let after = vec![
            crate::cache::tests::meta("m1", "archive"),
            crate::cache::tests::meta("m3", "inbox"),
        ];
        assert_eq!(count_new(&before, &after), 1);
    }

    #[test]
    fn csv_fields_are_safe_for_excel() {
        assert_eq!(csv_field("Hello"), "Hello");
        assert_eq!(csv_field("a;b"), "\"a;b\"");
        assert_eq!(csv_field("say \"hi\";"), "\"say \"\"hi\"\";\"");
        assert_eq!(csv_field("=HYPERLINK(1)"), "'=HYPERLINK(1)");
        assert_eq!(csv_field("line\nbreak"), "line break");
    }

    #[test]
    fn errors_serialize_as_french_text() {
        let text = serde_json::to_string(&ServiceError::NotLoggedIn).unwrap_or_default();
        assert!(text.contains("reconnecte-toi"));
    }
}
