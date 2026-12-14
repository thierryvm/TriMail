//! SQLite backend of the local cache (ADR 0007).
//!
//! One file per account under the user data directory. The file only holds
//! metadata (no message body) and can be deleted at any time: a corrupt
//! file or an unknown schema is thrown away and rebuilt by the next sync.
//! The only data that would be lost is the queue of actions not yet sent.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, ErrorCode, OptionalExtension as _, Row, params};

use crate::cache::{CacheError, MailCache, MessageMeta};
use crate::jwt::is_valid_account_id;
use crate::queue::{Action, QueuedAction};

const APP_DIR: &str = "TriMail";
const CACHE_DIR: &str = "cache";
const MAX_PROVIDER_LEN: usize = 16;

/// Bumped on every incompatible schema change; an older file is rebuilt.
///
/// Version 2: message ids are Graph immutable ids (ADR 0011).
const SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = "
CREATE TABLE messages (
    id        TEXT PRIMARY KEY NOT NULL,
    folder_id TEXT NOT NULL,
    sender    TEXT,
    sender_name TEXT,
    recipients TEXT NOT NULL DEFAULT '',
    other     INTEGER NOT NULL DEFAULT 0,
    subject   TEXT,
    received  TEXT,
    is_read   INTEGER NOT NULL,
    flagged   INTEGER NOT NULL
);
CREATE INDEX messages_folder ON messages (folder_id);
CREATE TABLE delta_links (
    folder_id TEXT PRIMARY KEY NOT NULL,
    link      TEXT NOT NULL
);
CREATE TABLE actions (
    seq         INTEGER PRIMARY KEY AUTOINCREMENT,
    kind        TEXT NOT NULL,
    message_id  TEXT NOT NULL,
    from_folder TEXT,
    to_folder   TEXT,
    new_value   INTEGER,
    was_value   INTEGER,
    sent        INTEGER NOT NULL DEFAULT 0
);
";

/// Maps a SQLite error to a cache error that never carries mail content:
/// only the SQLite result code is kept.
#[allow(clippy::needless_pass_by_value)] // used as `map_err(storage)`
fn storage(err: rusqlite::Error) -> CacheError {
    match err.sqlite_error_code() {
        Some(code) => CacheError::Storage(format!("sqlite {code:?}")),
        None => CacheError::Storage("sqlite".to_owned()),
    }
}

fn io_error(err: &std::io::Error) -> CacheError {
    CacheError::Storage(format!("cache file: {:?}", err.kind()))
}

/// Why opening a cache file failed.
#[derive(Debug, PartialEq, Eq)]
enum Opening {
    /// The file is not a usable TriMail cache: it may be thrown away.
    Unusable,
    /// Anything else (lock held by another process, permissions, I/O):
    /// the file must be kept, since it may hold unsent actions.
    Failed(CacheError),
}

impl Opening {
    fn into_error(self) -> CacheError {
        match self {
            Self::Unusable => CacheError::Storage("cache file unusable".to_owned()),
            Self::Failed(err) => err,
        }
    }
}

/// Only a damaged or foreign file is unusable; every other SQLite error
/// (busy, locked, I/O, permissions) is transient or environmental.
#[allow(clippy::needless_pass_by_value)] // used as `map_err(classify)`
fn classify(err: rusqlite::Error) -> Opening {
    match err.sqlite_error_code() {
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => Opening::Unusable,
        _ => Opening::Failed(storage(err)),
    }
}

/// Restricts a path to its owner on Unix (`0o600` file, `0o700` folder).
/// Windows relies on the private ACL of the user profile.
#[cfg_attr(not(unix), allow(clippy::unnecessary_wraps, unused_variables))]
fn restrict(path: &Path, mode: u32) -> Result<(), CacheError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .map_err(|err| io_error(&err))?;
    }
    Ok(())
}

/// Whether a provider name is safe in a file name (`graph`, `imap`…).
#[must_use]
pub fn is_valid_provider(provider: &str) -> bool {
    !provider.is_empty()
        && provider.len() <= MAX_PROVIDER_LEN
        && provider.bytes().all(|b| b.is_ascii_lowercase())
}

/// Per-user data directory, from environment lookups.
///
/// Windows: `%LOCALAPPDATA%`; macOS: `~/Library/Application Support`;
/// elsewhere `$XDG_DATA_HOME` or `~/.local/share`. Relative values are
/// ignored, as the XDG specification asks.
fn data_dir(var: &dyn Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let absolute = |p: PathBuf| p.is_absolute().then_some(p);
    if cfg!(windows) {
        var("LOCALAPPDATA").and_then(absolute)
    } else if cfg!(target_os = "macos") {
        var("HOME")
            .and_then(absolute)
            .map(|h| h.join("Library").join("Application Support"))
    } else {
        var("XDG_DATA_HOME").and_then(absolute).or_else(|| {
            var("HOME")
                .and_then(absolute)
                .map(|h| h.join(".local").join("share"))
        })
    }
}

/// Path of the cache file of one account, or `None` when the provider or
/// the account id is unsafe, or no data directory is known.
#[must_use]
pub fn cache_path(
    var: &dyn Fn(&str) -> Option<PathBuf>,
    provider: &str,
    account_id: &str,
) -> Option<PathBuf> {
    if !is_valid_provider(provider) || !is_valid_account_id(account_id) {
        return None;
    }
    data_dir(var).map(|dir| {
        dir.join(APP_DIR)
            .join(CACHE_DIR)
            .join(format!("{provider}-{account_id}.sqlite3"))
    })
}

/// [`cache_path`] read from the process environment.
#[must_use]
pub fn default_cache_path(provider: &str, account_id: &str) -> Option<PathBuf> {
    cache_path(
        &|name| std::env::var_os(name).map(PathBuf::from),
        provider,
        account_id,
    )
}

/// Deletes the cache file of an account and its side files (rollback
/// journal, WAL), if present.
///
/// Side files go first and the main file last: a stale hot journal or WAL
/// left next to a recreated database could be replayed into it, while a
/// main file that is still present simply marks an unfinished wipe that the
/// next call completes.
///
/// # Errors
///
/// [`CacheError::Storage`] when a file exists but cannot be removed.
pub fn wipe(path: &Path) -> Result<(), CacheError> {
    let side = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    for file in [
        side("-journal"),
        side("-wal"),
        side("-shm"),
        path.to_path_buf(),
    ] {
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(io_error(&err)),
        }
    }
    Ok(())
}

/// Creates an empty file readable by its owner only (0600 on Unix), so
/// that SQLite, which reuses the mode for its journal, never widens it.
fn create_private(path: &Path) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path).map(drop)
}

/// Mail cache stored in one SQLite file.
#[derive(Debug)]
pub struct SqliteCache {
    conn: Connection,
}

impl SqliteCache {
    /// Opens the cache file, creating it (and its folder) when missing.
    ///
    /// A file that is not a usable TriMail cache (corrupt, foreign or older
    /// schema) is deleted and recreated empty. Any other failure (file locked
    /// by another TriMail, permissions, I/O) is returned and the file is
    /// kept, because it may hold actions not yet sent.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when the file cannot be created or opened.
    pub fn open(path: &Path) -> Result<Self, CacheError> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|err| io_error(&err))?;
            restrict(dir, 0o700)?;
        }
        match Self::open_existing(path) {
            Ok(cache) => Ok(cache),
            Err(Opening::Failed(err)) => Err(err),
            Err(Opening::Unusable) => {
                wipe(path)?;
                Self::open_existing(path).map_err(Opening::into_error)
            }
        }
    }

    /// An empty cache that lives in memory only.
    ///
    /// # Errors
    ///
    /// [`CacheError::Storage`] when SQLite cannot start.
    pub fn open_in_memory() -> Result<Self, CacheError> {
        let conn = Connection::open_in_memory().map_err(storage)?;
        Self::prepare(conn).map_err(Opening::into_error)
    }

    fn open_existing(path: &Path) -> Result<Self, Opening> {
        match create_private(path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                // A file left by an older build or a restore may be wider.
                restrict(path, 0o600).map_err(Opening::Failed)?;
            }
            Err(err) => return Err(Opening::Failed(io_error(&err))),
        }
        let conn = Connection::open(path).map_err(classify)?;
        Self::prepare(conn)
    }

    /// Checks the schema, creating it in an empty database.
    fn prepare(conn: Connection) -> Result<Self, Opening> {
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(classify)?;
        if version == SCHEMA_VERSION {
            let ok: String = conn
                .query_row("PRAGMA quick_check", [], |row| row.get(0))
                .map_err(classify)?;
            if ok != "ok" {
                return Err(Opening::Unusable);
            }
            return Ok(Self { conn });
        }
        let tables: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_master", [], |row| row.get(0))
            .map_err(classify)?;
        if version != 0 || tables != 0 {
            return Err(Opening::Unusable);
        }
        conn.execute_batch(&format!(
            "BEGIN; {SCHEMA} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"
        ))
        .map_err(classify)?;
        Ok(Self { conn })
    }
}

/// Recipients are stored one per line; an address never holds a newline.
fn join_recipients(to: &[String]) -> String {
    to.iter()
        .filter(|address| !address.contains('\n'))
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n")
}

fn split_recipients(stored: &str) -> Vec<String> {
    stored
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Columns read by [`message_from_row`], in order.
const MESSAGE_COLUMNS: &str =
    "id, folder_id, sender, subject, received, is_read, flagged, sender_name, recipients, other";

fn message_from_row(row: &Row<'_>) -> rusqlite::Result<MessageMeta> {
    Ok(MessageMeta {
        id: row.get(0)?,
        folder_id: row.get(1)?,
        from: row.get(2)?,
        subject: row.get(3)?,
        received: row.get(4)?,
        is_read: row.get(5)?,
        flagged: row.get(6)?,
        from_name: row.get(7)?,
        to: split_recipients(&row.get::<_, String>(8)?),
        other: row.get(9)?,
    })
}

/// Raw columns of one `actions` row.
struct ActionRow {
    seq: i64,
    kind: String,
    message_id: String,
    from_folder: Option<String>,
    to_folder: Option<String>,
    new_value: Option<bool>,
    was_value: Option<bool>,
    sent: bool,
}

impl ActionRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            seq: row.get(0)?,
            kind: row.get(1)?,
            message_id: row.get(2)?,
            from_folder: row.get(3)?,
            to_folder: row.get(4)?,
            new_value: row.get(5)?,
            was_value: row.get(6)?,
            sent: row.get(7)?,
        })
    }

    fn into_queued(self) -> Result<QueuedAction, CacheError> {
        let bad = || CacheError::Storage("malformed queued action".to_owned());
        let seq = u64::try_from(self.seq).map_err(|_| bad())?;
        let id = self.message_id;
        let action = match self.kind.as_str() {
            "move" => Action::Move {
                id,
                from: self.from_folder.ok_or_else(bad)?,
                to: self.to_folder.ok_or_else(bad)?,
            },
            "set_read" => Action::SetRead {
                id,
                read: self.new_value.ok_or_else(bad)?,
                was: self.was_value.ok_or_else(bad)?,
            },
            "set_flag" => Action::SetFlag {
                id,
                flagged: self.new_value.ok_or_else(bad)?,
                was: self.was_value.ok_or_else(bad)?,
            },
            _ => return Err(bad()),
        };
        Ok(QueuedAction {
            seq,
            action,
            sent: self.sent,
        })
    }
}

impl MailCache for SqliteCache {
    fn upsert_message(&mut self, message: MessageMeta) -> Result<(), CacheError> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO messages
                 (id, folder_id, sender, subject, received, is_read, flagged,
                  sender_name, recipients, other)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    message.id,
                    message.folder_id,
                    message.from,
                    message.subject,
                    message.received,
                    message.is_read,
                    message.flagged,
                    message.from_name,
                    join_recipients(&message.to),
                    message.other
                ],
            )
            .map_err(storage)?;
        Ok(())
    }

    fn remove_message(&mut self, id: &str) -> Result<(), CacheError> {
        self.conn
            .execute("DELETE FROM messages WHERE id = ?1", [id])
            .map_err(storage)?;
        Ok(())
    }

    fn message(&self, id: &str) -> Result<Option<MessageMeta>, CacheError> {
        self.conn
            .query_row(
                &format!("SELECT {MESSAGE_COLUMNS} FROM messages WHERE id = ?1"),
                [id],
                message_from_row,
            )
            .optional()
            .map_err(storage)
    }

    fn all_messages(&self) -> Result<Vec<MessageMeta>, CacheError> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {MESSAGE_COLUMNS} FROM messages"))
            .map_err(storage)?;
        let rows = stmt.query_map([], message_from_row).map_err(storage)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(storage)
    }

    fn folder_len(&self, folder_id: &str) -> Result<usize, CacheError> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
                [folder_id],
                |row| row.get(0),
            )
            .map_err(storage)?;
        usize::try_from(count).map_err(|_| CacheError::Storage("bad count".to_owned()))
    }

    fn clear_folder(&mut self, folder_id: &str) -> Result<(), CacheError> {
        let tx = self.conn.transaction().map_err(storage)?;
        tx.execute("DELETE FROM messages WHERE folder_id = ?1", [folder_id])
            .map_err(storage)?;
        tx.execute("DELETE FROM delta_links WHERE folder_id = ?1", [folder_id])
            .map_err(storage)?;
        tx.commit().map_err(storage)
    }

    fn delta_link(&self, folder_id: &str) -> Result<Option<String>, CacheError> {
        self.conn
            .query_row(
                "SELECT link FROM delta_links WHERE folder_id = ?1",
                [folder_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage)
    }

    fn set_delta_link(&mut self, folder_id: &str, link: &str) -> Result<(), CacheError> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO delta_links (folder_id, link) VALUES (?1, ?2)",
                [folder_id, link],
            )
            .map_err(storage)?;
        Ok(())
    }

    fn push_action(&mut self, action: Action) -> Result<u64, CacheError> {
        let kind = action.kind();
        let (id, from, to, new_value, was_value) = match action {
            Action::Move { id, from, to } => (id, Some(from), Some(to), None, None),
            Action::SetRead { id, read, was } => (id, None, None, Some(read), Some(was)),
            Action::SetFlag { id, flagged, was } => (id, None, None, Some(flagged), Some(was)),
        };
        self.conn
            .execute(
                "INSERT INTO actions
                 (kind, message_id, from_folder, to_folder, new_value, was_value)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![kind, id, from, to, new_value, was_value],
            )
            .map_err(storage)?;
        u64::try_from(self.conn.last_insert_rowid())
            .map_err(|_| CacheError::Storage("bad sequence number".to_owned()))
    }

    fn actions(&self) -> Result<Vec<QueuedAction>, CacheError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT seq, kind, message_id, from_folder, to_folder,
                        new_value, was_value, sent
                 FROM actions ORDER BY seq",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map([], ActionRow::read)
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        rows.into_iter().map(ActionRow::into_queued).collect()
    }

    fn mark_sent(&mut self, seq: u64) -> Result<(), CacheError> {
        let key = i64::try_from(seq).map_err(|_| CacheError::UnknownAction(seq))?;
        let changed = self
            .conn
            .execute("UPDATE actions SET sent = 1 WHERE seq = ?1", [key])
            .map_err(storage)?;
        if changed == 0 {
            return Err(CacheError::UnknownAction(seq));
        }
        Ok(())
    }

    fn remove_action(&mut self, seq: u64) -> Result<(), CacheError> {
        let key = i64::try_from(seq).map_err(|_| CacheError::UnknownAction(seq))?;
        let changed = self
            .conn
            .execute("DELETE FROM actions WHERE seq = ?1", [key])
            .map_err(storage)?;
        if changed == 0 {
            return Err(CacheError::UnknownAction(seq));
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::cache::tests::meta;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("trimail-tests")
            .join(format!("sqlite-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("cache").join("graph-test.sqlite3")
    }

    #[test]
    fn stores_reads_and_clears_messages() -> Result<(), CacheError> {
        let mut cache = SqliteCache::open_in_memory()?;
        cache.upsert_message(meta("m1", "inbox"))?;
        let mut read = meta("m1", "inbox");
        read.is_read = true;
        read.flagged = true;
        read.subject = None;
        cache.upsert_message(read.clone())?;
        cache.upsert_message(meta("m2", "archive"))?;
        assert_eq!(cache.message("m1")?, Some(read));
        assert_eq!(cache.folder_len("inbox")?, 1);
        cache.set_delta_link("inbox", "https://graph.microsoft.com/v1.0/a")?;
        cache.set_delta_link("inbox", "https://graph.microsoft.com/v1.0/b")?;
        cache.set_delta_link("archive", "https://graph.microsoft.com/v1.0/c")?;
        assert_eq!(
            cache.delta_link("inbox")?.as_deref(),
            Some("https://graph.microsoft.com/v1.0/b")
        );
        cache.clear_folder("inbox")?;
        assert_eq!(cache.folder_len("inbox")?, 0);
        assert_eq!(cache.folder_len("archive")?, 1);
        assert_eq!(cache.delta_link("inbox")?, None);
        assert!(cache.delta_link("archive")?.is_some());
        cache.remove_message("m2")?;
        cache.remove_message("m2")?;
        assert_eq!(cache.message("m2")?, None);
        Ok(())
    }

    #[test]
    fn queue_round_trips_every_action_kind() -> Result<(), CacheError> {
        let mut cache = SqliteCache::open_in_memory()?;
        let pushed = [
            Action::Move {
                id: "m1".to_owned(),
                from: "inbox".to_owned(),
                to: "archive".to_owned(),
            },
            Action::SetRead {
                id: "m1".to_owned(),
                read: true,
                was: false,
            },
            Action::SetFlag {
                id: "m2".to_owned(),
                flagged: false,
                was: true,
            },
        ];
        let mut seqs = Vec::new();
        for action in pushed.clone() {
            seqs.push(cache.push_action(action)?);
        }
        assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]));
        cache.mark_sent(seqs[0])?;
        let queued = cache.actions()?;
        let actions: Vec<Action> = queued.iter().map(|q| q.action.clone()).collect();
        assert_eq!(actions, pushed);
        assert!(queued[0].sent && !queued[1].sent);
        cache.remove_action(seqs[1])?;
        assert_eq!(cache.actions()?.len(), 2);
        assert_eq!(cache.mark_sent(99), Err(CacheError::UnknownAction(99)));
        assert_eq!(cache.remove_action(99), Err(CacheError::UnknownAction(99)));
        assert_eq!(
            cache.mark_sent(u64::MAX),
            Err(CacheError::UnknownAction(u64::MAX))
        );
        Ok(())
    }

    #[test]
    fn sequence_numbers_are_never_reused() -> Result<(), CacheError> {
        let mut cache = SqliteCache::open_in_memory()?;
        let read = Action::SetRead {
            id: "m1".to_owned(),
            read: true,
            was: false,
        };
        let first = cache.push_action(read.clone())?;
        cache.remove_action(first)?;
        assert!(cache.push_action(read)? > first);
        Ok(())
    }

    #[test]
    fn data_survives_a_reopen() -> Result<(), CacheError> {
        let path = temp_path("reopen");
        {
            let mut cache = SqliteCache::open(&path)?;
            cache.upsert_message(meta("m1", "inbox"))?;
            cache.push_action(Action::SetFlag {
                id: "m1".to_owned(),
                flagged: true,
                was: false,
            })?;
        }
        let cache = SqliteCache::open(&path)?;
        assert_eq!(cache.message("m1")?, Some(meta("m1", "inbox")));
        assert_eq!(cache.actions()?.len(), 1);
        Ok(())
    }

    #[test]
    fn corrupt_file_is_rebuilt_empty() -> Result<(), CacheError> {
        let path = temp_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"this is not a database, just some bytes").unwrap();
        let mut cache = SqliteCache::open(&path)?;
        assert_eq!(cache.folder_len("inbox")?, 0);
        cache.upsert_message(meta("m1", "inbox"))?;
        assert!(cache.message("m1")?.is_some());
        Ok(())
    }

    #[test]
    fn unknown_schema_is_rebuilt() -> Result<(), CacheError> {
        let path = temp_path("schema");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE other (x); PRAGMA user_version = 99;")
                .unwrap();
        }
        let mut cache = SqliteCache::open(&path)?;
        cache.upsert_message(meta("m1", "inbox"))?;
        assert_eq!(cache.folder_len("inbox")?, 1);
        Ok(())
    }

    #[test]
    fn wipe_removes_the_file_and_tolerates_absence() -> Result<(), CacheError> {
        let path = temp_path("wipe");
        drop(SqliteCache::open(&path)?);
        assert!(path.exists());
        wipe(&path)?;
        assert!(!path.exists());
        wipe(&path)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private_on_unix() -> Result<(), CacheError> {
        use std::os::unix::fs::PermissionsExt as _;
        let path = temp_path("mode");
        drop(SqliteCache::open(&path)?);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        Ok(())
    }

    #[test]
    fn locked_file_is_kept_with_its_queue() -> Result<(), CacheError> {
        let path = temp_path("locked");
        {
            let mut cache = SqliteCache::open(&path)?;
            cache.push_action(Action::SetRead {
                id: "m1".to_owned(),
                read: true,
                was: false,
            })?;
        }
        let holder = Connection::open(&path).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        // Another TriMail holds the lock: opening fails, nothing is wiped.
        assert!(SqliteCache::open(&path).is_err());
        holder.execute_batch("COMMIT;").unwrap();
        drop(holder);
        assert_eq!(SqliteCache::open(&path)?.actions()?.len(), 1);
        Ok(())
    }

    #[test]
    fn only_damage_makes_a_file_unusable() {
        let failure = |code| rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        assert_eq!(
            classify(failure(rusqlite::ffi::SQLITE_NOTADB)),
            Opening::Unusable
        );
        assert_eq!(
            classify(failure(rusqlite::ffi::SQLITE_CORRUPT)),
            Opening::Unusable
        );
        for code in [
            rusqlite::ffi::SQLITE_BUSY,
            rusqlite::ffi::SQLITE_LOCKED,
            rusqlite::ffi::SQLITE_CANTOPEN,
            rusqlite::ffi::SQLITE_IOERR,
            rusqlite::ffi::SQLITE_PERM,
        ] {
            assert!(
                matches!(classify(failure(code)), Opening::Failed(_)),
                "{code}"
            );
        }
    }

    #[test]
    fn wipe_removes_side_files() -> Result<(), CacheError> {
        let path = temp_path("side");
        drop(SqliteCache::open(&path)?);
        let mut sides = Vec::new();
        for suffix in ["-journal", "-wal", "-shm"] {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            fs::write(&name, b"x").unwrap();
            sides.push(PathBuf::from(name));
        }
        wipe(&path)?;
        assert!(sides.iter().all(|side| !side.exists()));
        Ok(())
    }

    #[test]
    fn wipe_keeps_the_main_file_until_side_files_are_gone() -> Result<(), CacheError> {
        let path = temp_path("side-stuck");
        drop(SqliteCache::open(&path)?);
        // A non-empty directory cannot be removed by `remove_file`, on any OS.
        let mut journal = path.as_os_str().to_owned();
        journal.push("-journal");
        fs::create_dir_all(PathBuf::from(journal).join("inner")).unwrap();
        assert!(wipe(&path).is_err());
        assert!(path.exists(), "main file must outlive a stuck side file");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn existing_wide_file_is_tightened_on_unix() -> Result<(), CacheError> {
        use std::os::unix::fs::PermissionsExt as _;
        let path = temp_path("wide");
        drop(SqliteCache::open(&path)?);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        drop(SqliteCache::open(&path)?);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let dir_mode = fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dir_mode & 0o777, 0o700);
        Ok(())
    }

    #[test]
    fn errors_do_not_leak_content() {
        let message = storage(rusqlite::Error::InvalidQuery).to_string();
        assert_eq!(message, "cache storage error: sqlite");
    }

    #[test]
    fn path_rejects_unsafe_names() {
        let root = if cfg!(windows) { "C:\\data" } else { "/data" };
        let var = |_: &str| Some(PathBuf::from(root));
        let path = cache_path(&var, "graph", "abc-123_X").unwrap();
        assert!(path.ends_with(Path::new("TriMail/cache/graph-abc-123_X.sqlite3")));
        assert!(path.starts_with(root));
        for (provider, id) in [
            ("graph", "../evil"),
            ("graph", ""),
            ("graph", "a/b"),
            ("", "abc"),
            ("Graph", "abc"),
            ("gr-aph", "abc"),
            ("../x", "abc"),
        ] {
            assert!(cache_path(&var, provider, id).is_none(), "{provider} {id}");
        }
    }

    #[test]
    fn path_ignores_relative_data_dirs() {
        let var = |_: &str| Some(PathBuf::from("relative"));
        assert!(cache_path(&var, "graph", "abc").is_none());
    }
}
