//! `trimail` command line: sign in, sign out and check the connection to a
//! Microsoft mailbox through Microsoft Graph.

use std::io::Write as _;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde::Deserialize;

use trimail::accounts::{self, Account, AccountList, AccountsError};
use trimail::auth::{self, AuthError};
use trimail::store::{KeyringStore, StoreError, TokenStore};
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
    store.save(&tokens.account_id, &tokens.refresh_token)?;
    let saved = list.upsert(Account {
        provider: PROVIDER_GRAPH.to_owned(),
        id: tokens.account_id.clone(),
        label: label.clone(),
    });
    if let Err(err) = saved {
        // Do not leave an orphan token behind an account the list does not know.
        let _ = store.delete(&tokens.account_id);
        return Err(err.into());
    }
    println!("Compte « {label} » connecté.");
    Ok(())
}

fn logout(
    store: &impl TokenStore,
    list: &AccountList,
    selector: Option<&str>,
) -> Result<(), CliError> {
    let account = select_account(&list.load()?, selector)?;
    store.delete(&account.id)?;
    list.remove(&account.provider, &account.id)?;
    println!("Compte « {} » déconnecté et jeton effacé.", account.label);
    println!("Pour retirer aussi l'autorisation chez Microsoft : {REVOKE_URL}");
    Ok(())
}

async fn status(
    client_id: &ClientId,
    store: &impl TokenStore,
    list: &AccountList,
    selector: Option<&str>,
) -> Result<(), CliError> {
    let account = select_account(&list.load()?, selector)?;
    let refresh_token = store.load(&account.id)?.ok_or(CliError::NotLoggedIn)?;
    let refreshed = auth::refresh(client_id, &refresh_token).await?;
    if let Some(rotated) = &refreshed.refresh_token {
        store.save(&account.id, rotated)?;
    }
    let counts = inbox_counts(&refreshed.access_token).await?;
    println!("Compte « {} » : connecté.", account.label);
    println!(
        "Boîte de réception : {} messages, dont {} non lus.",
        counts.total_item_count, counts.unread_item_count
    );
    Ok(())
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

    #[test]
    fn cli_parses() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
