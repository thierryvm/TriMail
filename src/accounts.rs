//! The list of signed-in accounts, kept in a small JSON file in the user's
//! configuration directory.
//!
//! The file holds no secret and no personal data: for each account, only
//! the stable opaque identifier (the keyring key) and a label the user chose.
//! The e-mail address is never stored.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::jwt::is_valid_account_id;

/// Name of the application directory inside the configuration directory.
const APP_DIR: &str = "TriMail";

/// Name of the account list file.
const ACCOUNTS_FILE: &str = "accounts.json";

/// Label used when the user gives none.
pub const DEFAULT_LABEL: &str = "Microsoft";

/// Longest label accepted, in characters.
const MAX_LABEL_CHARS: usize = 64;

/// Largest account file read, in bytes.
const MAX_FILE_LEN: u64 = 64 * 1024;

/// Why the account list could not be used.
#[derive(Debug, thiserror::Error)]
pub enum AccountsError {
    /// No configuration directory could be determined.
    #[error("impossible de trouver le dossier de configuration de l'utilisateur")]
    NoConfigDir,
    /// Reading or writing the file failed.
    #[error("lecture ou écriture du fichier des comptes impossible ({0})")]
    Io(std::io::ErrorKind),
    /// The file is not valid.
    #[error("le fichier des comptes est illisible ou trop grand")]
    Corrupt,
    /// The label is empty, too long or contains control characters.
    #[error("libellé invalide : 1 à 64 caractères, sans caractère de contrôle")]
    InvalidLabel,
    /// The account identifier is not safe.
    #[error("identifiant de compte invalide")]
    InvalidAccount,
}

impl From<std::io::Error> for AccountsError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.kind())
    }
}

/// One signed-in account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Provider of the account (`graph` for Microsoft, see ADR 0006).
    pub provider: String,
    /// Stable opaque identifier, also the keyring key.
    pub id: String,
    /// Label chosen by the user.
    pub label: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct AccountsFile {
    #[serde(default)]
    accounts: Vec<Account>,
}

/// Checks and normalises a label given by the user.
///
/// # Errors
///
/// Returns [`AccountsError::InvalidLabel`] for an empty or too long label,
/// or one with control or invisible formatting characters.
pub fn validate_label(raw: Option<&str>) -> Result<String, AccountsError> {
    let label = raw.map_or(DEFAULT_LABEL, str::trim);
    if label.is_empty()
        || label.chars().count() > MAX_LABEL_CHARS
        || label.chars().any(|c| c.is_control() || is_format_char(c))
    {
        return Err(AccountsError::InvalidLabel);
    }
    Ok(label.to_owned())
}

/// Invisible formatting characters (Unicode category Cf) that can reorder or
/// hide text in a terminal: bidi controls, zero-width marks, BOM, tags.
fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

/// The account list file and the operations on it.
#[derive(Debug, Clone)]
pub struct AccountList {
    path: PathBuf,
}

impl AccountList {
    /// The account list in the default configuration directory of this OS.
    ///
    /// # Errors
    ///
    /// Returns [`AccountsError::NoConfigDir`] when no directory is found.
    pub fn open_default() -> Result<Self, AccountsError> {
        let base = config_dir(&|name| std::env::var_os(name).map(PathBuf::from))
            .ok_or(AccountsError::NoConfigDir)?;
        Ok(Self::at(base.join(APP_DIR).join(ACCOUNTS_FILE)))
    }

    /// The account list stored at `path`.
    #[must_use]
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    /// Where the list is stored.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// All accounts; an absent file means no account.
    ///
    /// # Errors
    ///
    /// Returns [`AccountsError`] when the file cannot be read or is invalid.
    pub fn load(&self) -> Result<Vec<Account>, AccountsError> {
        let meta = match fs::metadata(&self.path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };
        if meta.len() > MAX_FILE_LEN {
            return Err(AccountsError::Corrupt);
        }
        let bytes = fs::read(&self.path)?;
        let file: AccountsFile =
            serde_json::from_slice(&bytes).map_err(|_| AccountsError::Corrupt)?;
        if file.accounts.iter().any(|a| !is_valid_account_id(&a.id)) {
            return Err(AccountsError::Corrupt);
        }
        Ok(file.accounts)
    }

    /// Adds an account or updates its label.
    ///
    /// # Errors
    ///
    /// Returns [`AccountsError`] when the identifier is invalid or the file
    /// cannot be read or written.
    pub fn upsert(&self, account: Account) -> Result<(), AccountsError> {
        if !is_valid_account_id(&account.id) {
            return Err(AccountsError::InvalidAccount);
        }
        let mut accounts = self.load()?;
        match accounts
            .iter_mut()
            .find(|a| a.provider == account.provider && a.id == account.id)
        {
            Some(existing) => existing.label = account.label,
            None => accounts.push(account),
        }
        self.save(accounts)
    }

    /// Removes an account; returns whether it was present.
    ///
    /// # Errors
    ///
    /// Returns [`AccountsError`] when the file cannot be read or written.
    pub fn remove(&self, provider: &str, id: &str) -> Result<bool, AccountsError> {
        let mut accounts = self.load()?;
        let before = accounts.len();
        accounts.retain(|a| !(a.provider == provider && a.id == id));
        if accounts.len() == before {
            return Ok(false);
        }
        self.save(accounts)?;
        Ok(true)
    }

    /// Writes the file atomically: a temporary file next to it, then a
    /// rename, so a crash never leaves a half-written list.
    fn save(&self, accounts: Vec<Account>) -> Result<(), AccountsError> {
        let dir = self.path.parent().ok_or(AccountsError::NoConfigDir)?;
        fs::create_dir_all(dir)?;
        let json = serde_json::to_vec_pretty(&AccountsFile { accounts })
            .map_err(|_| AccountsError::Corrupt)?;
        let tmp = self.path.with_extension("json.tmp");
        // A leftover from a crashed run (or a planted file or link) is
        // removed, then the temporary file is created fresh, never reused.
        match fs::remove_file(&tmp) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        {
            let mut file = create_private(&tmp)?;
            file.write_all(&json)?;
            file.sync_all()?;
        }
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

/// Creates a new file, failing if one already exists, readable by its owner
/// only on Unix. On Windows the file inherits the ACL of the user's profile
/// directory.
fn create_private(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// The per-user configuration directory of this OS, from environment
/// variables (injected so tests stay hermetic):
///
/// - Windows: `%APPDATA%`
/// - macOS: `$HOME/Library/Application Support`
/// - Linux and others: `$XDG_CONFIG_HOME`, else `$HOME/.config`
///
/// Relative paths are ignored, as the XDG specification requires.
fn config_dir(var: &dyn Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let absolute = |p: PathBuf| p.is_absolute().then_some(p);
    if cfg!(windows) {
        var("APPDATA").and_then(absolute)
    } else if cfg!(target_os = "macos") {
        var("HOME")
            .and_then(absolute)
            .map(|home| home.join("Library").join("Application Support"))
    } else {
        var("XDG_CONFIG_HOME")
            .and_then(absolute)
            .or_else(|| var("HOME").and_then(absolute).map(|h| h.join(".config")))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn temp_list(name: &str) -> AccountList {
        let dir = std::env::temp_dir()
            .join("trimail-tests")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        AccountList::at(dir.join(ACCOUNTS_FILE))
    }

    fn account(id: &str, label: &str) -> Account {
        Account {
            provider: "graph".to_owned(),
            id: id.to_owned(),
            label: label.to_owned(),
        }
    }

    #[test]
    fn label_defaults_and_validates() {
        assert_eq!(validate_label(None).unwrap(), DEFAULT_LABEL);
        assert_eq!(validate_label(Some("  Perso ")).unwrap(), "Perso");
        for bad in ["", "   ", "a\nb", "\u{1b}[31m", &"é".repeat(65)] {
            assert!(validate_label(Some(bad)).is_err(), "{bad:?}");
        }
        assert!(validate_label(Some(&"é".repeat(64))).is_ok());
    }

    #[test]
    fn label_rejects_bidi_and_invisible_characters() {
        for bad in [
            "perso\u{202E}gpj",
            "a\u{200B}b",
            "a\u{200E}",
            "\u{2066}x\u{2069}",
            "\u{061C}x",
            "\u{FEFF}perso",
            "a\u{00AD}b",
            "a\u{E0041}",
        ] {
            assert!(validate_label(Some(bad)).is_err(), "{bad:?}");
        }
        assert!(validate_label(Some("Boîte perso – 2026")).is_ok());
    }

    #[test]
    fn missing_file_means_no_account() {
        let list = temp_list("missing");
        assert_eq!(list.load().unwrap(), Vec::new());
    }

    #[test]
    fn upsert_and_remove_round_trip() {
        let list = temp_list("roundtrip");
        list.upsert(account("abc", "Perso")).unwrap();
        list.upsert(account("def", "Travail")).unwrap();
        list.upsert(account("abc", "Hotmail")).unwrap();
        assert_eq!(
            list.load().unwrap(),
            vec![account("abc", "Hotmail"), account("def", "Travail")]
        );
        assert!(list.remove("graph", "abc").unwrap());
        assert!(!list.remove("graph", "abc").unwrap());
        assert_eq!(list.load().unwrap(), vec![account("def", "Travail")]);
        assert!(!list.path().with_extension("json.tmp").exists());
    }

    #[test]
    fn rejects_unsafe_ids_and_corrupt_files() {
        let list = temp_list("corrupt");
        assert!(matches!(
            list.upsert(account("../x", "x")),
            Err(AccountsError::InvalidAccount)
        ));
        fs::create_dir_all(list.path().parent().unwrap()).unwrap();
        fs::write(list.path(), b"not json").unwrap();
        assert!(matches!(list.load(), Err(AccountsError::Corrupt)));
        fs::write(
            list.path(),
            br#"{"accounts":[{"provider":"graph","id":"a b","label":"x"}]}"#,
        )
        .unwrap();
        assert!(matches!(list.load(), Err(AccountsError::Corrupt)));
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private_on_unix() {
        use std::os::unix::fs::PermissionsExt as _;
        let list = temp_list("private");
        list.upsert(account("abc", "x")).unwrap();
        let mode = fs::metadata(list.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn config_dir_ignores_relative_paths() {
        let vars = |name: &str| match name {
            "APPDATA" | "XDG_CONFIG_HOME" => Some(PathBuf::from("relative")),
            _ => None,
        };
        assert_eq!(config_dir(&vars), None);
    }
}
