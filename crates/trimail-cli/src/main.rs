//! `trimail` command line: sign in, sign out, check the connection to a
//! Microsoft mailbox and sync its folders into the local cache.

use std::io::Write as _;
use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand};
use serde::Deserialize;

use trimail::accounts::{self, Account, AccountList, AccountsError};
use trimail::auth::{self, AuthError};
use trimail::secret::Secret;
use trimail::sqlite_cache::{self, SqliteCache};
use trimail::store::{KeyringStore, StoreError, TokenStore};
use trimail::sync::{self, FetchError, GraphSource, SyncError, SyncStats};
use trimail::throttle::{RetryPolicy, TokioSleeper};
use trimail::{CLIENT_ID_ENV, ClientId, ClientIdError};

/// Provider name of Microsoft accounts in the account list (ADR 0006).
const PROVIDER_GRAPH: &str = "graph";

/// Inbox counters, the only data `status` reads from the mailbox.
const INBOX_URL: &str =
    "https://graph.microsoft.com/v1.0/me/mailFolders/inbox?$select=totalItemCount,unreadItemCount";

/// Largest Graph response body accepted by `status`.
const MAX_GRAPH_BODY: usize = 64 * 1024;

/// Where the user can revoke TriMail's access to a Microsoft account.
const REVOKE_URL: &str = "https://account.live.com/consent/Manage";

/// TriMail : gère ta boîte Outlook.com / Hotmail via Microsoft Graph.
#[derive(Parser)]
#[command(name = "trimail", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Connecte un compte Microsoft (ouvre le navigateur).
    Login {
        /// Connexion par code à saisir sur un autre appareil, sans navigateur local.
        #[arg(long)]
        device_code: bool,
        /// Libellé du compte (par défaut « Microsoft »).
        #[arg(long)]
        label: Option<String>,
    },
    /// Déconnecte un compte et efface son jeton du trousseau.
    Logout {
        /// Libellé ou identifiant du compte (facultatif s'il n'y en a qu'un).
        #[arg(long)]
        account: Option<String>,
    },
    /// Vérifie la connexion et affiche les compteurs de la boîte de réception.
    Status {
        /// Libellé ou identifiant du compte (facultatif s'il n'y en a qu'un).
        #[arg(long)]
        account: Option<String>,
    },
    /// Met à jour le cache local depuis la boîte en ligne (synchronisation delta).
    Sync {
        /// Libellé ou identifiant du compte (facultatif s'il n'y en a qu'un).
        #[arg(long)]
        account: Option<String>,
        /// Dossier à synchroniser, répétable : inbox, archive, sentitems,
        /// drafts, junkemail, deleteditems (par défaut : inbox).
        #[arg(long = "folder", value_name = "DOSSIER")]
        folders: Vec<String>,
    },
}

#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error("{}", config_message(*.0))]
    Config(ClientIdError),
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Accounts(#[from] AccountsError),
    #[error("aucun compte connecté ; lance `trimail login`")]
    NoAccount,
    #[error("plusieurs comptes sont connectés ; précise lequel avec `--account <libellé>`")]
    AmbiguousAccount,
    #[error("aucun compte ne correspond à ce libellé ou identifiant")]
    UnknownAccount,
    #[error("ce compte n'a plus de jeton dans le trousseau ; relance `trimail login`")]
    NotLoggedIn,
    #[error("Microsoft Graph a répondu avec le code HTTP {0}")]
    Graph(u16),
    #[error("impossible de joindre Microsoft Graph ; vérifie la connexion réseau")]
    Network,
    #[error("réponse inattendue de Microsoft Graph")]
    GraphParse,
    #[error("dossier inconnu « {0} » ; choix possibles : {1}")]
    UnknownFolder(String, String),
    #[error("impossible de déterminer l'emplacement du cache local")]
    CachePath,
    #[error("cache local : {0}")]
    Cache(#[from] trimail::cache::CacheError),
    #[error(
        "impossible d'effacer le cache local ({0}) ; ferme toute autre instance de TriMail puis relance `trimail logout` (rien d'autre n'a été effacé)"
    )]
    CacheWipe(trimail::cache::CacheError),
    #[error(
        "Microsoft Graph reste injoignable ou limite encore les requêtes après {0} essais ; réessaie plus tard"
    )]
    Throttled(u32),
    #[error(
        "trop d'erreurs réseau ou de limitations pendant cette synchronisation ; réessaie plus tard (la synchronisation reprendra où elle s'est arrêtée)"
    )]
    RetryBudget,
    #[error(
        "le renouvellement de la session a échoué ; relance `trimail sync`, puis `trimail login` si le problème persiste"
    )]
    TokenRefresh,
    #[error("lien de synchronisation inattendu de Microsoft Graph refusé")]
    UnexpectedLink,
    #[error(
        "Microsoft Graph renvoie le même lien de synchronisation en boucle ; réessaie plus tard"
    )]
    Stuck,
    #[error(
        "la synchronisation a dépassé le temps alloué ; relance `trimail sync` pour continuer (rien n'est perdu)"
    )]
    OutOfTime,
    #[error(
        "Microsoft Graph a répondu avec le code HTTP {0} ; relance `trimail sync` (la synchronisation reprendra où elle s'est arrêtée)"
    )]
    SyncHttp(u16),
    #[error("réponse de Microsoft Graph trop volumineuse")]
    TooLarge,
    #[error("lien de synchronisation hors de Microsoft Graph refusé")]
    ForeignLink,
    #[error("Microsoft Graph refuse encore l'état de synchronisation après un redémarrage complet")]
    ResyncLoop,
    #[error("trop de pages de synchronisation en une fois ; relance `trimail sync`")]
    TooManyPages,
}

impl From<SyncError> for CliError {
    fn from(err: SyncError) -> Self {
        match err {
            SyncError::UnknownFolder => Self::UnknownFolder("?".to_owned(), folder_choices()),
            SyncError::Fetch(fetch) => match fetch {
                FetchError::Http { status, .. } => Self::SyncHttp(status),
                FetchError::Network => Self::Network,
                FetchError::TooLarge => Self::TooLarge,
                FetchError::Parse => Self::GraphParse,
                FetchError::Throttled { attempts } => Self::Throttled(attempts),
                FetchError::ForeignUrl => Self::ForeignLink,
                FetchError::RetryBudget => Self::RetryBudget,
                FetchError::TokenRefresh => Self::TokenRefresh,
            },
            SyncError::Delta(delta) => match delta {
                trimail::delta::DeltaError::ForeignLink => Self::ForeignLink,
                trimail::delta::DeltaError::Cache(cache) => Self::Cache(cache),
                _ => Self::GraphParse,
            },
            SyncError::Cache(cache) => Self::Cache(cache),
            SyncError::ResyncLoop => Self::ResyncLoop,
            SyncError::TooManyPages => Self::TooManyPages,
            SyncError::UnexpectedLink => Self::UnexpectedLink,
            SyncError::Stuck => Self::Stuck,
            SyncError::OutOfTime => Self::OutOfTime,
        }
    }
}

fn folder_choices() -> String {
    sync::FOLDERS
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ")
}

fn config_message(err: ClientIdError) -> String {
    match err {
        ClientIdError::Empty => format!(
            "la variable {CLIENT_ID_ENV} n'est pas définie ; renseigne l'identifiant d'application Entra"
        ),
        ClientIdError::NotAGuid => {
            format!("la variable {CLIENT_ID_ENV} ne contient pas un identifiant (GUID) valide")
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FolderCounts {
    total_item_count: u64,
    unread_item_count: u64,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Erreur : {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Commands) -> Result<(), CliError> {
    let store = KeyringStore;
    match command {
        Commands::Login { device_code, label } => {
            let label = accounts::validate_label(label.as_deref())?;
            login(
                &client_id()?,
                &store,
                &AccountList::open_default()?,
                label,
                device_code,
            )
            .await
        }
        Commands::Logout { account } => {
            logout(&store, &AccountList::open_default()?, account.as_deref())
        }
        Commands::Status { account } => {
            status(
                &client_id()?,
                &store,
                &AccountList::open_default()?,
                account.as_deref(),
            )
            .await
        }
        Commands::Sync { account, folders } => {
            let folders = checked_folders(folders)?;
            sync_command(
                &client_id()?,
                &store,
                &AccountList::open_default()?,
                account.as_deref(),
                &folders,
            )
            .await
        }
    }
}

fn client_id() -> Result<ClientId, CliError> {
    let raw = std::env::var(CLIENT_ID_ENV).unwrap_or_default();
    ClientId::parse(&raw).map_err(CliError::Config)
}

async fn login(
    client_id: &ClientId,
    store: &impl TokenStore,
    list: &AccountList,
    label: String,
    device_code: bool,
) -> Result<(), CliError> {
    let tokens = if device_code {
        auth::login_device_code(client_id, |uri, code| {
            println!("Ouvre {uri} sur n'importe quel appareil et saisis le code : {code}");
            println!("En attente de la connexion…");
            flush_stdout();
        })
        .await?
    } else {
        auth::login_pkce(client_id, |url| {
            println!("Connexion dans le navigateur…");
            if !auth::open_browser(url) {
                println!(
                    "Le navigateur ne s'est pas ouvert. Copie cette adresse dans ton navigateur :"
                );
                println!("{url}");
            }
            flush_stdout();
        })
        .await?
    };
    save_account(
        store,
        list,
        &tokens.account_id,
        tokens.refresh_token.reveal(),
        &label,
    )?;
    println!("Compte « {label} » connecté.");
    Ok(())
}

/// Stores the refresh token, then records the account in the list.
///
/// If the list cannot be written, the keyring is put back as it was: the
/// previous token is restored on a re-login, and a first login leaves no
/// orphan token behind an account the list does not know.
fn save_account(
    store: &impl TokenStore,
    list: &AccountList,
    account_id: &str,
    refresh_token: &str,
    label: &str,
) -> Result<(), CliError> {
    let previous = store.load(account_id)?;
    store.save(account_id, refresh_token)?;
    let saved = list.upsert(Account {
        provider: PROVIDER_GRAPH.to_owned(),
        id: account_id.to_owned(),
        label: label.to_owned(),
    });
    if let Err(err) = saved {
        // Best effort: the list error is the one worth reporting.
        let _ = match previous {
            Some(token) => store.save(account_id, token.reveal()),
            None => store.delete(account_id),
        };
        return Err(err.into());
    }
    Ok(())
}

fn logout(
    store: &impl TokenStore,
    list: &AccountList,
    selector: Option<&str>,
) -> Result<(), CliError> {
    let account = select_account(&list.load()?, selector)?;
    let cache_file = sqlite_cache::default_cache_path(PROVIDER_GRAPH, &account.id);
    forget_account(store, list, &account, cache_file.as_deref())?;
    println!(
        "Compte « {} » déconnecté : jeton et cache local effacés.",
        account.label
    );
    println!("Pour retirer aussi l'autorisation chez Microsoft : {REVOKE_URL}");
    Ok(())
}

/// Removes everything kept locally for an account. The cache goes first:
/// if it cannot be located or deleted, the token and the list entry stay,
/// so running `logout` again retries the whole thing instead of leaving
/// mail behind with no account pointing to it.
fn forget_account(
    store: &impl TokenStore,
    list: &AccountList,
    account: &Account,
    cache_file: Option<&std::path::Path>,
) -> Result<(), CliError> {
    let path = cache_file.ok_or(CliError::CachePath)?;
    sqlite_cache::wipe(path).map_err(CliError::CacheWipe)?;
    store.delete(&account.id)?;
    list.remove(&account.provider, &account.id)?;
    Ok(())
}

async fn status(
    client_id: &ClientId,
    store: &impl TokenStore,
    list: &AccountList,
    selector: Option<&str>,
) -> Result<(), CliError> {
    let account = select_account(&list.load()?, selector)?;
    let access_token = access_token(client_id, store, &account).await?;
    let counts = inbox_counts(access_token.reveal()).await?;
    println!("Compte « {} » : connecté.", account.label);
    println!(
        "Boîte de réception : {} messages, dont {} non lus.",
        counts.total_item_count, counts.unread_item_count
    );
    Ok(())
}

/// Exchanges the stored refresh token for an access token, saving the
/// rotated refresh token when Microsoft sends one.
async fn access_token(
    client_id: &ClientId,
    store: &impl TokenStore,
    account: &Account,
) -> Result<Secret, CliError> {
    let refresh_token = store.load(&account.id)?.ok_or(CliError::NotLoggedIn)?;
    let refreshed = auth::refresh(client_id, &refresh_token).await?;
    if let Some(rotated) = &refreshed.refresh_token {
        store.save(&account.id, rotated.reveal())?;
    }
    Ok(refreshed.access_token)
}

/// Renews the access token mid-sync through the same path as
/// [`access_token`], so a rotated refresh token is saved. Errors are not
/// shown: the sync reports a failed renewal on its own.
struct Renewer<'a, S> {
    client_id: &'a ClientId,
    store: &'a S,
    account: &'a Account,
}

impl<S: TokenStore> sync::TokenSource for Renewer<'_, S> {
    async fn fresh_token(&mut self) -> Option<Secret> {
        access_token(self.client_id, self.store, self.account)
            .await
            .ok()
    }
}

/// Validates the requested folders before any network call; defaults to the
/// inbox and drops duplicates while keeping the order.
fn checked_folders(requested: Vec<String>) -> Result<Vec<String>, CliError> {
    if requested.is_empty() {
        return Ok(vec!["inbox".to_owned()]);
    }
    let mut folders: Vec<String> = Vec::new();
    for folder in requested {
        if !sync::is_known_folder(&folder) {
            return Err(CliError::UnknownFolder(folder, folder_choices()));
        }
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    Ok(folders)
}

async fn sync_command(
    client_id: &ClientId,
    store: &impl TokenStore,
    list: &AccountList,
    selector: Option<&str>,
    folders: &[String],
) -> Result<(), CliError> {
    let account = select_account(&list.load()?, selector)?;
    let path =
        sqlite_cache::default_cache_path(PROVIDER_GRAPH, &account.id).ok_or(CliError::CachePath)?;
    let mut cache = SqliteCache::open(&path)?;
    let access_token = access_token(client_id, store, &account).await?;
    let mut source = GraphSource::new(
        auth::http_client()?,
        access_token,
        RetryPolicy::default(),
        TokioSleeper,
        Renewer {
            client_id,
            store,
            account: &account,
        },
    );
    // One deadline for the whole run, so many folders cannot add up.
    let deadline = Instant::now() + sync::RUN_TIME_BUDGET;
    println!("Compte « {} » : synchronisation…", account.label);
    for folder in folders {
        let stats = sync::sync_folder_until(&mut cache, folder, &mut source, deadline).await?;
        println!("{}", sync_summary(folder, &stats));
    }
    Ok(())
}

/// One line per folder, counts only.
fn sync_summary(folder: &str, stats: &SyncStats) -> String {
    let name = sync::FOLDERS
        .iter()
        .find(|(id, _)| *id == folder)
        .map_or(folder, |(_, name)| *name);
    let restarted = if stats.restarted {
        " (resynchronisation complète)"
    } else {
        ""
    };
    format!(
        "{name} : {} nouveaux ou modifiés, {} retirés{restarted}.",
        stats.upserts, stats.removals
    )
}

async fn inbox_counts(access_token: &str) -> Result<FolderCounts, CliError> {
    let http = auth::http_client()?;
    let resp = http
        .get(INBOX_URL)
        .bearer_auth(access_token)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| CliError::Network)?;
    let mut resp = resp;
    let code = resp.status();
    if !code.is_success() {
        return Err(CliError::Graph(code.as_u16()));
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_GRAPH_BODY as u64)
    {
        return Err(CliError::GraphParse);
    }
    // Read chunk by chunk so an oversized body is dropped before it is
    // held in memory, whatever the announced length.
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| CliError::Network)? {
        if body.len() + chunk.len() > MAX_GRAPH_BODY {
            return Err(CliError::GraphParse);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| CliError::GraphParse)
}

/// Picks the account named by `selector` (label, case-insensitive, or exact
/// id), or the only account when no selector is given.
fn select_account(accounts: &[Account], selector: Option<&str>) -> Result<Account, CliError> {
    let graph = accounts.iter().filter(|a| a.provider == PROVIDER_GRAPH);
    match selector {
        None => {
            let mut matches = graph;
            let first = matches.next().ok_or(CliError::NoAccount)?;
            if matches.next().is_some() {
                return Err(CliError::AmbiguousAccount);
            }
            Ok(first.clone())
        }
        Some(wanted) => {
            let wanted = wanted.trim();
            if let Some(by_id) = graph.clone().find(|a| a.id == wanted) {
                return Ok(by_id.clone());
            }
            let mut matches = graph.filter(|a| a.label.to_lowercase() == wanted.to_lowercase());
            let first = matches.next().ok_or(CliError::UnknownAccount)?;
            if matches.next().is_some() {
                return Err(CliError::AmbiguousAccount);
            }
            Ok(first.clone())
        }
    }
}

fn flush_stdout() {
    let _ = std::io::stdout().flush();
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn account(id: &str, label: &str) -> Account {
        Account {
            provider: PROVIDER_GRAPH.to_owned(),
            id: id.to_owned(),
            label: label.to_owned(),
        }
    }

    #[test]
    fn single_account_is_the_default() {
        let list = [account("a1", "Perso")];
        assert_eq!(select_account(&list, None).unwrap().id, "a1");
    }

    #[test]
    fn no_account_is_reported() {
        assert!(matches!(
            select_account(&[], None),
            Err(CliError::NoAccount)
        ));
    }

    #[test]
    fn several_accounts_need_a_selector() {
        let list = [account("a1", "Perso"), account("a2", "Travail")];
        assert!(matches!(
            select_account(&list, None),
            Err(CliError::AmbiguousAccount)
        ));
        assert_eq!(select_account(&list, Some("travail")).unwrap().id, "a2");
        assert_eq!(select_account(&list, Some("a1")).unwrap().id, "a1");
        assert!(matches!(
            select_account(&list, Some("autre")),
            Err(CliError::UnknownAccount)
        ));
    }

    #[test]
    fn duplicate_labels_are_ambiguous() {
        let list = [account("a1", "Microsoft"), account("a2", "microsoft")];
        assert!(matches!(
            select_account(&list, Some("Microsoft")),
            Err(CliError::AmbiguousAccount)
        ));
    }

    #[test]
    fn other_providers_are_ignored() {
        let mut other = account("g1", "Perso");
        other.provider = "imap".to_owned();
        let list = [other, account("a1", "Perso")];
        assert_eq!(select_account(&list, None).unwrap().id, "a1");
    }

    #[test]
    fn folder_counts_parse_graph_shape() {
        let body = br#"{"@odata.context":"x","totalItemCount":42,"unreadItemCount":3}"#;
        let counts: FolderCounts = serde_json::from_slice(body).unwrap();
        assert_eq!(counts.total_item_count, 42);
        assert_eq!(counts.unread_item_count, 3);
    }

    /// In-memory token store (the library's fake is test-only there).
    #[derive(Default)]
    struct MemoryStore(std::cell::RefCell<std::collections::HashMap<String, String>>);

    impl TokenStore for MemoryStore {
        fn save(&self, account_id: &str, refresh_token: &str) -> Result<(), StoreError> {
            self.0
                .borrow_mut()
                .insert(account_id.to_owned(), refresh_token.to_owned());
            Ok(())
        }

        fn load(&self, account_id: &str) -> Result<Option<Secret>, StoreError> {
            Ok(self
                .0
                .borrow()
                .get(account_id)
                .map(|t| Secret::from(t.as_str())))
        }

        fn delete(&self, account_id: &str) -> Result<(), StoreError> {
            self.0.borrow_mut().remove(account_id);
            Ok(())
        }
    }

    fn test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir()
            .join("trimail-main-tests")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A list that can never be written: its parent "directory" is a file.
    fn broken_list(name: &str) -> AccountList {
        let blocker = test_dir(name).join("not-a-dir");
        std::fs::write(&blocker, b"x").unwrap();
        AccountList::at(blocker.join("accounts.json"))
    }

    #[test]
    fn failed_relogin_keeps_previous_token() {
        let store = MemoryStore::default();
        store.save("a1", "old-rt").unwrap();
        let list = broken_list("relogin");
        assert!(save_account(&store, &list, "a1", "new-rt", "Perso").is_err());
        assert_eq!(
            store.load("a1").unwrap().as_ref().map(Secret::reveal),
            Some("old-rt")
        );
    }

    #[test]
    fn failed_first_login_leaves_no_token() {
        let store = MemoryStore::default();
        let list = broken_list("first");
        assert!(save_account(&store, &list, "a1", "rt", "Perso").is_err());
        assert_eq!(store.load("a1").unwrap(), None);
    }

    #[test]
    fn successful_login_saves_token_and_account() {
        let store = MemoryStore::default();
        let list = AccountList::at(test_dir("ok").join("accounts.json"));
        save_account(&store, &list, "a1", "rt", "Perso").unwrap();
        assert_eq!(
            store.load("a1").unwrap().as_ref().map(Secret::reveal),
            Some("rt")
        );
        assert_eq!(list.load().unwrap(), vec![account("a1", "Perso")]);
    }

    #[test]
    fn logout_wipes_cache_token_and_account() {
        let dir = test_dir("logout");
        let store = MemoryStore::default();
        let list = AccountList::at(dir.join("accounts.json"));
        save_account(&store, &list, "a1", "rt", "Perso").unwrap();
        let cache_file = dir.join("graph-a1.sqlite3");
        SqliteCache::open(&cache_file).unwrap();
        assert!(cache_file.exists());
        forget_account(&store, &list, &account("a1", "Perso"), Some(&cache_file)).unwrap();
        assert!(!cache_file.exists());
        assert_eq!(store.load("a1").unwrap(), None);
        assert!(list.load().unwrap().is_empty());
    }

    #[test]
    fn logout_keeps_token_when_cache_cannot_be_removed() {
        let dir = test_dir("logout-stuck");
        let store = MemoryStore::default();
        let list = AccountList::at(dir.join("accounts.json"));
        save_account(&store, &list, "a1", "rt", "Perso").unwrap();
        // A non-empty directory in place of the cache file cannot be removed
        // by `remove_file`, on any OS.
        let cache_file = dir.join("graph-a1.sqlite3");
        std::fs::create_dir_all(cache_file.join("inner")).unwrap();
        assert!(matches!(
            forget_account(&store, &list, &account("a1", "Perso"), Some(&cache_file)),
            Err(CliError::CacheWipe(_))
        ));
        assert_eq!(
            store.load("a1").unwrap().as_ref().map(Secret::reveal),
            Some("rt")
        );
        assert_eq!(list.load().unwrap(), vec![account("a1", "Perso")]);
    }

    #[test]
    fn logout_keeps_token_when_cache_location_is_unknown() {
        let dir = test_dir("logout-nopath");
        let store = MemoryStore::default();
        let list = AccountList::at(dir.join("accounts.json"));
        save_account(&store, &list, "a1", "rt", "Perso").unwrap();
        assert!(matches!(
            forget_account(&store, &list, &account("a1", "Perso"), None),
            Err(CliError::CachePath)
        ));
        assert_eq!(
            store.load("a1").unwrap().as_ref().map(Secret::reveal),
            Some("rt")
        );
        assert_eq!(list.load().unwrap(), vec![account("a1", "Perso")]);
    }

    #[test]
    fn cli_parses() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn sync_parses_repeated_folders() {
        use clap::Parser;
        let cli = Cli::try_parse_from([
            "trimail",
            "sync",
            "--folder",
            "inbox",
            "--folder",
            "junkemail",
        ])
        .unwrap();
        match cli.command {
            Commands::Sync { account, folders } => {
                assert_eq!(account, None);
                assert_eq!(folders, ["inbox", "junkemail"]);
            }
            _ => panic!("expected the sync command"),
        }
    }

    #[test]
    fn folders_default_to_inbox() {
        assert_eq!(checked_folders(Vec::new()).unwrap(), ["inbox"]);
    }

    #[test]
    fn folders_are_deduplicated_in_order() {
        let requested = ["junkemail", "inbox", "junkemail"]
            .map(String::from)
            .to_vec();
        assert_eq!(checked_folders(requested).unwrap(), ["junkemail", "inbox"]);
    }

    #[test]
    fn unknown_folder_is_refused_before_any_network_call() {
        let requested = ["inbox", "../secret"].map(String::from).to_vec();
        let err = checked_folders(requested).unwrap_err();
        assert!(matches!(&err, CliError::UnknownFolder(name, _) if name == "../secret"));
        assert!(err.to_string().contains("deleteditems"));
    }

    #[test]
    fn summary_shows_counts_and_french_folder_name() {
        let stats = SyncStats {
            pages: 3,
            upserts: 12,
            removals: 2,
            restarted: true,
        };
        let line = sync_summary("inbox", &stats);
        assert!(line.contains("12 nouveaux ou modifiés"), "{line}");
        assert!(line.contains("2 retirés"), "{line}");
        assert!(line.contains("resynchronisation complète"), "{line}");
        assert!(!line.starts_with("inbox"), "{line}");
    }

    #[test]
    fn sync_errors_map_to_actionable_messages() {
        let throttled: CliError = SyncError::Fetch(FetchError::Throttled { attempts: 6 }).into();
        assert!(throttled.to_string().contains("réessaie plus tard"));
        let expired: CliError = SyncError::Fetch(FetchError::Http {
            status: 401,
            code: None,
        })
        .into();
        assert!(expired.to_string().contains("relance `trimail sync`"));
        assert!(matches!(
            CliError::from(SyncError::ResyncLoop),
            CliError::ResyncLoop
        ));
        let budget: CliError = SyncError::Fetch(FetchError::RetryBudget).into();
        assert!(budget.to_string().contains("reprendra"));
        let renewal: CliError = SyncError::Fetch(FetchError::TokenRefresh).into();
        assert!(renewal.to_string().contains("trimail login"));
        let late = CliError::from(SyncError::OutOfTime);
        assert!(late.to_string().contains("rien n'est perdu"));
        assert!(matches!(
            CliError::from(SyncError::UnexpectedLink),
            CliError::UnexpectedLink
        ));
        assert!(matches!(CliError::from(SyncError::Stuck), CliError::Stuck));
    }
}
