//! Full backup of a mailbox to `.eml` files (ADR 0013).
//!
//! Every message of every folder is saved in its MIME form, the way
//! Outlook exports it, under a directory tree that mirrors the mailbox:
//! `<root>/02 Assurances/Ethias/2026-12-08 1929 - Contrat [1a2b3c4d].eml`.
//! A `.eml` file opens with a double-click in Outlook, so the backup is
//! readable without TriMail.
//!
//! The backup is incremental: `trimail-index.tsv` lists the message ids
//! already saved and their file, so a second run only fetches new mail and
//! an interrupted run carries on where it stopped. A file is written to a
//! `.part` name first and renamed once complete, so a half-written file is
//! never taken for a saved message.
//!
//! The index is also the safety net of the clean-up: TriMail never moves a
//! message whose id is not in it (see [`saved_ids`]).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::future::Future;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::delta::GRAPH_ORIGIN;
use crate::folders::MailFolder;
use crate::graph_actions::{is_graph_id, path_segment};
use crate::sync::{FetchError, GraphSource, PageSource, TokenSource};
use crate::throttle::Sleeper;

/// Index of saved messages, at the root of the backup.
pub const INDEX_FILE: &str = "trimail-index.tsv";

/// Largest message saved. Outlook.com refuses bigger ones anyway.
pub const MAX_MIME: usize = 200 * 1024 * 1024;

/// Longest folder or subject part of a file name, in characters.
const MAX_NAME: usize = 60;

/// Deepest folder level followed, against a parent loop.
const MAX_DEPTH: usize = 32;

/// Where messages come from: Microsoft Graph in the app, a script in tests.
pub trait BackupSource {
    /// One JSON page (folder listing).
    fn page(&mut self, url: &str) -> impl Future<Output = Result<Value, FetchError>>;
    /// The MIME content of one message.
    fn mime(&mut self, id: &str) -> impl Future<Output = Result<Vec<u8>, FetchError>>;
}

impl<S: Sleeper, T: TokenSource> BackupSource for GraphSource<S, T> {
    async fn page(&mut self, url: &str) -> Result<Value, FetchError> {
        self.new_round();
        self.fetch(url).await
    }

    async fn mime(&mut self, id: &str) -> Result<Vec<u8>, FetchError> {
        self.new_round();
        if !is_graph_id(id) {
            return Err(FetchError::Parse);
        }
        let url = format!("{GRAPH_ORIGIN}v1.0/me/messages/{}/$value", path_segment(id));
        self.fetch_bytes(&url, MAX_MIME).await
    }
}

/// Progress of a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupProgress {
    /// Folder being saved.
    pub folder: String,
    /// Messages handled so far (saved, already there or failed).
    pub done: usize,
    /// Messages in the mailbox, as Outlook counts them.
    pub total: usize,
}

/// What a backup did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BackupReport {
    /// Folders gone through.
    pub folders: usize,
    /// Messages saved by this run.
    pub saved: usize,
    /// Messages already in the backup.
    pub already: usize,
    /// Messages that could not be saved (they stay untouched by TriMail).
    pub failed: usize,
    /// Folders that could not be listed in full.
    pub incomplete_folders: usize,
    /// Bytes written by this run.
    pub bytes: u64,
    /// Messages in the backup after this run.
    pub in_backup: usize,
}

impl BackupReport {
    /// Every message of the mailbox is in the backup.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.failed == 0 && self.incomplete_folders == 0
    }
}

/// Why a backup stopped.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    /// The backup folder cannot be written.
    #[error("le dossier de sauvegarde n'est pas accessible en écriture ({0})")]
    Io(String),
}

fn io(err: &std::io::Error) -> BackupError {
    BackupError::Io(err.kind().to_string())
}

/// A folder or file name part that Windows, macOS and Linux all accept.
#[must_use]
pub fn safe_name(text: &str, fallback: &str) -> String {
    let mut out: String = text
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.chars().count() > MAX_NAME {
        out = out
            .chars()
            .take(MAX_NAME)
            .collect::<String>()
            .trim_end()
            .to_owned();
    }
    let out = out.trim_end_matches(['.', ' ']).trim_start().to_owned();
    if out.is_empty() || out.chars().all(|c| c == '.' || c == '_') && out.contains('.') {
        return fallback.to_owned();
    }
    let stem = out
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved { format!("_{out}") } else { out }
}

/// Eight hex digits that tell two messages apart in a file name.
fn short_hash(id: &str) -> String {
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    format!("{:08x}", hasher.finish() & 0xffff_ffff)
}

/// File name of one message: date, hour, subject, short id hash.
#[must_use]
pub fn file_name(id: &str, received: Option<&str>, subject: Option<&str>) -> String {
    let when = received
        .filter(|r| r.len() >= 16 && r.is_char_boundary(16))
        .map(|r| format!("{} {}{} - ", &r[..10], &r[11..13], &r[14..16]))
        .filter(|w| {
            w.chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '-' | ' '))
        })
        .unwrap_or_default();
    let subject = safe_name(subject.unwrap_or_default(), "(sans objet)");
    format!("{when}{subject} [{}].eml", short_hash(id))
}

/// Relative directory of every folder, mirroring the mailbox tree. Two
/// folders that would share a directory get a number.
#[must_use]
pub fn folder_dirs(tree: &[MailFolder]) -> HashMap<String, PathBuf> {
    let by_id: HashMap<&str, &MailFolder> = tree.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut out = HashMap::new();
    let mut taken: HashSet<PathBuf> = HashSet::new();
    for folder in tree {
        let mut parts = vec![safe_name(&folder.name, "Dossier")];
        let mut parent = folder.parent_id.as_deref();
        while let Some(p) = parent.and_then(|id| by_id.get(id)) {
            if parts.len() >= MAX_DEPTH {
                break;
            }
            parts.push(safe_name(&p.name, "Dossier"));
            parent = p.parent_id.as_deref();
        }
        parts.reverse();
        let base: PathBuf = parts.iter().collect();
        let mut dir = base.clone();
        let mut n = 2;
        while taken.contains(&dir) {
            let mut alt = base.clone();
            alt.set_file_name(format!("{} ({n})", parts.last().map_or("", String::as_str)));
            dir = alt;
            n += 1;
        }
        taken.insert(dir.clone());
        out.insert(folder.id.clone(), dir);
    }
    out
}

/// The ids of every message in the backup at `root`, whose file is still
/// there. TriMail moves nothing outside this set.
///
/// # Errors
///
/// When the index exists but cannot be read.
pub fn saved_ids(root: &Path) -> Result<HashSet<String>, BackupError> {
    Ok(read_index(root)?.into_keys().collect())
}

fn read_index(root: &Path) -> Result<HashMap<String, PathBuf>, BackupError> {
    let text = match fs::read_to_string(root.join(INDEX_FILE)) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(err) => return Err(io(&err)),
    };
    let mut out = HashMap::new();
    for line in text.lines() {
        let Some((id, rel)) = line.split_once('\t') else {
            continue;
        };
        let rel: PathBuf = rel.split('/').collect();
        if is_graph_id(id)
            && rel
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            && root.join(&rel).is_file()
        {
            out.insert(id.to_owned(), rel);
        }
    }
    Ok(out)
}

fn list_url(folder_id: &str) -> Option<String> {
    is_graph_id(folder_id).then(|| {
        format!(
            "{GRAPH_ORIGIN}v1.0/me/mailFolders/{}/messages?$select=id,receivedDateTime,subject&$top=100",
            path_segment(folder_id)
        )
    })
}

/// One message to save.
struct Item {
    id: String,
    received: Option<String>,
    subject: Option<String>,
}

/// Lists every message of a folder. `None` when the listing broke off.
async fn list_folder<S: BackupSource>(source: &mut S, folder_id: &str) -> Option<Vec<Item>> {
    let mut url = list_url(folder_id);
    let mut items = Vec::new();
    let mut pages = 0;
    while let Some(current) = url.take() {
        pages += 1;
        if pages > 10_000 {
            return None;
        }
        let page = source.page(&current).await.ok()?;
        for value in page.get("value")?.as_array()? {
            let text = |k: &str| value.get(k).and_then(Value::as_str).map(str::to_owned);
            let Some(id) = text("id").filter(|id| is_graph_id(id)) else {
                continue;
            };
            items.push(Item {
                id,
                received: text("receivedDateTime"),
                subject: text("subject"),
            });
        }
        url = match page.get("@odata.nextLink") {
            Some(Value::String(next))
                if next.starts_with(GRAPH_ORIGIN) && next.contains("/messages") =>
            {
                Some(next.clone())
            }
            None | Some(Value::Null) => None,
            Some(_) => return None,
        };
    }
    Some(items)
}

/// Saves every message of `tree` under `root`, skipping those already
/// saved. Never changes anything in the mailbox.
///
/// # Errors
///
/// [`BackupError::Io`] when `root` cannot be written. A message that
/// cannot be fetched is counted in [`BackupReport::failed`] and the run
/// goes on.
pub async fn run<S: BackupSource>(
    source: &mut S,
    tree: &[MailFolder],
    root: &Path,
    mut progress: impl FnMut(BackupProgress),
) -> Result<BackupReport, BackupError> {
    fs::create_dir_all(root).map_err(|e| io(&e))?;
    let mut index = read_index(root)?;
    let mut index_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(INDEX_FILE))
        .map_err(|e| io(&e))?;
    let dirs = folder_dirs(tree);
    let total = tree
        .iter()
        .map(|f| usize::try_from(f.total).unwrap_or(usize::MAX))
        .fold(0_usize, usize::saturating_add);
    let mut report = BackupReport::default();
    let mut done = 0;
    for folder in tree {
        let Some(dir) = dirs.get(&folder.id) else {
            continue;
        };
        report.folders += 1;
        progress(BackupProgress {
            folder: folder.name.clone(),
            done,
            total,
        });
        let Some(items) = list_folder(source, &folder.id).await else {
            report.incomplete_folders += 1;
            continue;
        };
        for item in items {
            done += 1;
            if done % 25 == 0 {
                progress(BackupProgress {
                    folder: folder.name.clone(),
                    done,
                    total,
                });
            }
            if index.contains_key(&item.id) {
                report.already += 1;
                continue;
            }
            let Ok(bytes) = source.mime(&item.id).await else {
                report.failed += 1;
                continue;
            };
            let rel = dir.join(file_name(
                &item.id,
                item.received.as_deref(),
                item.subject.as_deref(),
            ));
            let path = root.join(&rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| io(&e))?;
            }
            let part = path.with_extension("eml.part");
            fs::write(&part, &bytes).map_err(|e| io(&e))?;
            fs::rename(&part, &path).map_err(|e| io(&e))?;
            let rel_text: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            writeln!(index_file, "{}\t{}", item.id, rel_text.join("/")).map_err(|e| io(&e))?;
            report.saved += 1;
            report.bytes += bytes.len() as u64;
            index.insert(item.id, rel);
        }
    }
    index_file.flush().map_err(|e| io(&e))?;
    report.in_backup = index.len();
    progress(BackupProgress {
        folder: String::new(),
        done: total.max(done),
        total: total.max(done),
    });
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder(id: &str, name: &str, parent: Option<&str>, total: u64) -> MailFolder {
        MailFolder {
            id: id.to_owned(),
            name: name.to_owned(),
            parent_id: parent.map(str::to_owned),
            well_known: None,
            total,
            unread: 0,
        }
    }

    /// Two folders, three messages; message `m3` cannot be fetched.
    struct Fake {
        mime_calls: Vec<String>,
    }

    impl BackupSource for Fake {
        async fn page(&mut self, url: &str) -> Result<Value, FetchError> {
            if url.contains("/mailFolders/F02/") {
                Ok(json!({ "value": [
                    { "id": "m1", "receivedDateTime": "2026-12-08T18:29:00Z", "subject": "Contrat: auto" },
                    { "id": "m2", "receivedDateTime": "2026-12-09T08:00:00Z", "subject": null }
                ]}))
            } else if url.contains("/mailFolders/F02a/") {
                Ok(json!({ "value": [
                    { "id": "m3", "receivedDateTime": "2026-12-10T08:00:00Z", "subject": "x" }
                ]}))
            } else {
                Err(FetchError::Http {
                    status: 404,
                    code: None,
                })
            }
        }

        async fn mime(&mut self, id: &str) -> Result<Vec<u8>, FetchError> {
            self.mime_calls.push(id.to_owned());
            if id == "m3" {
                return Err(FetchError::Network);
            }
            Ok(format!("Subject: {id}\r\n\r\nbody").into_bytes())
        }
    }

    fn temp_root(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("trimail-backup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn names_are_safe_everywhere() {
        assert_eq!(safe_name("02 Assurances", "x"), "02 Assurances");
        assert_eq!(
            safe_name("a/b\\c:d*e?f\"g<h>i|j", "x"),
            "a_b_c_d_e_f_g_h_i_j"
        );
        assert_eq!(safe_name("CON", "x"), "_CON");
        assert_eq!(safe_name("com1.txt", "x"), "_com1.txt");
        assert_eq!(safe_name("  trailing dots...  ", "x"), "trailing dots");
        assert_eq!(safe_name("..", "x"), "x");
        assert_eq!(safe_name("", "x"), "x");
        assert_eq!(safe_name(&"é".repeat(100), "x").chars().count(), MAX_NAME);
        let name = file_name("id", Some("2026-12-08T18:29:00Z"), Some("Re: facture"));
        assert!(
            name.starts_with("2026-12-08 1829 - Re_ facture ["),
            "{name}"
        );
        assert!(name.ends_with("].eml"));
        assert!(file_name("id", None, None).starts_with("(sans objet) ["));
        assert_ne!(file_name("a", None, None), file_name("b", None, None));
    }

    #[test]
    fn folder_tree_is_mirrored() {
        let tree = vec![
            folder("F02", "02 Assurances", None, 0),
            folder("F02a", "Ethias", Some("F02"), 0),
            folder("X", "Ethias", Some("F02"), 0),
        ];
        let dirs = folder_dirs(&tree);
        assert_eq!(dirs["F02a"], Path::new("02 Assurances").join("Ethias"));
        assert_eq!(dirs["X"], Path::new("02 Assurances").join("Ethias (2)"));
    }

    #[tokio::test]
    async fn backup_saves_eml_files_and_resumes() -> Result<(), BackupError> {
        let root = temp_root("resume");
        let tree = vec![
            folder("F02", "02 Assurances", None, 2),
            folder("F02a", "Ethias", Some("F02"), 1),
            folder("GONE", "Cassé", None, 4),
        ];
        let mut fake = Fake {
            mime_calls: Vec::new(),
        };
        let report = run(&mut fake, &tree, &root, |_| {}).await?;
        assert_eq!(report.saved, 2);
        assert_eq!(report.failed, 1);
        assert_eq!(report.incomplete_folders, 1);
        assert!(!report.complete());
        let saved = saved_ids(&root)?;
        assert_eq!(saved, HashSet::from(["m1".to_owned(), "m2".to_owned()]));
        let file = root.join("02 Assurances").join(file_name(
            "m1",
            Some("2026-12-08T18:29:00Z"),
            Some("Contrat: auto"),
        ));
        assert_eq!(
            fs::read(&file).map_err(|e| io(&e))?,
            b"Subject: m1\r\n\r\nbody"
        );

        // Second run: only the message that failed is fetched again.
        fake.mime_calls.clear();
        let again = run(&mut fake, &tree, &root, |_| {}).await?;
        assert_eq!(fake.mime_calls, vec!["m3".to_owned()]);
        assert_eq!(again.already, 2);
        assert_eq!(again.in_backup, 2);

        // A file removed by hand is saved again.
        fs::remove_file(&file).map_err(|e| io(&e))?;
        fake.mime_calls.clear();
        run(&mut fake, &tree, &root, |_| {}).await?;
        assert!(fake.mime_calls.contains(&"m1".to_owned()));
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn index_lines_cannot_escape_the_backup() -> Result<(), BackupError> {
        let root = temp_root("escape");
        fs::create_dir_all(&root).map_err(|e| io(&e))?;
        fs::write(
            root.join(INDEX_FILE),
            "m1\t../outside.eml\nm2\t/etc/passwd\nbad id\tx.eml\n",
        )
        .map_err(|e| io(&e))?;
        assert!(saved_ids(&root)?.is_empty());
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }
}
