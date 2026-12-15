//! The mailbox folder tree, read from Microsoft Graph.
//!
//! The analysis needs every folder, the ones Thierry created included, to
//! read all the mail and to propose a structure that builds on what is
//! already there. Folders are listed page by page through any
//! [`PageSource`], so tests need no network.

use serde_json::Value;

use crate::delta::GRAPH_ORIGIN;
use crate::sync::{FOLDERS, FetchError, PageSource};

/// Largest number of folders read: a mailbox with more is not normal, and
/// the cap keeps a looping answer from running forever.
pub const MAX_FOLDERS: usize = 2000;

/// Fields asked for each folder.
const FOLDER_SELECT: &str =
    "id,displayName,parentFolderId,childFolderCount,totalItemCount,unreadItemCount";

/// One mail folder.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MailFolder {
    /// Graph folder id.
    pub id: String,
    /// Name shown in Outlook.
    pub name: String,
    /// Parent folder id (the mailbox root for top-level folders).
    pub parent_id: Option<String>,
    /// Well-known name (`inbox`, `archive`...) when it is one of
    /// [`FOLDERS`].
    pub well_known: Option<String>,
    /// Messages in the folder.
    pub total: u64,
    /// Unread messages in the folder.
    pub unread: u64,
}

/// Why the folder tree could not be read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FolderError {
    /// Graph could not be read.
    #[error(transparent)]
    Fetch(#[from] FetchError),
    /// Graph answered something that is not a folder list.
    #[error("unexpected folder list from Microsoft Graph")]
    Malformed,
    /// More folders than [`MAX_FOLDERS`].
    #[error("too many folders")]
    TooMany,
}

/// First page of the top-level folders.
#[must_use]
pub fn root_url() -> String {
    format!("{GRAPH_ORIGIN}v1.0/me/mailFolders?$top=100&$select={FOLDER_SELECT}")
}

fn children_url(id: &str) -> Option<String> {
    let safe = !id.is_empty()
        && id.len() <= 512
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'+'));
    safe.then(|| {
        let id = id.replace('+', "%2B").replace('=', "%3D");
        format!(
            "{GRAPH_ORIGIN}v1.0/me/mailFolders/{id}/childFolders?$top=100&$select={FOLDER_SELECT}"
        )
    })
}

fn well_known_url(name: &str) -> String {
    format!("{GRAPH_ORIGIN}v1.0/me/mailFolders/{name}?$select=id")
}

fn parse_folder(item: &Value) -> Result<(MailFolder, u64), FolderError> {
    let text = |key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
    let count = |key: &str| item.get(key).and_then(Value::as_u64).unwrap_or(0);
    let id = text("id").ok_or(FolderError::Malformed)?;
    Ok((
        MailFolder {
            id,
            name: text("displayName").unwrap_or_default(),
            parent_id: text("parentFolderId"),
            well_known: None,
            total: count("totalItemCount"),
            unread: count("unreadItemCount"),
        },
        count("childFolderCount"),
    ))
}

/// Reads every page of one folder list, children first-level only.
async fn read_list<S: PageSource>(
    source: &mut S,
    first: String,
    out: &mut Vec<MailFolder>,
    parents: &mut Vec<String>,
) -> Result<(), FolderError> {
    let mut url = Some(first);
    while let Some(current) = url.take() {
        let page = source.fetch(&current).await?;
        let items = page
            .get("value")
            .and_then(Value::as_array)
            .ok_or(FolderError::Malformed)?;
        for item in items {
            let (folder, children) = parse_folder(item)?;
            if children > 0 {
                parents.push(folder.id.clone());
            }
            out.push(folder);
            if out.len() > MAX_FOLDERS {
                return Err(FolderError::TooMany);
            }
        }
        url = match page.get("@odata.nextLink") {
            Some(Value::String(next)) if next.starts_with(GRAPH_ORIGIN) => Some(next.clone()),
            None | Some(Value::Null) => None,
            Some(_) => return Err(FolderError::Malformed),
        };
    }
    Ok(())
}

/// Every folder of the mailbox, sub-folders included, with the well-known
/// ones named.
///
/// # Errors
///
/// [`FolderError`] when Graph cannot be read or answers oddly.
pub async fn list_all<S: PageSource>(source: &mut S) -> Result<Vec<MailFolder>, FolderError> {
    let mut folders = Vec::new();
    let mut parents = Vec::new();
    read_list(source, root_url(), &mut folders, &mut parents).await?;
    while let Some(parent) = parents.pop() {
        let Some(url) = children_url(&parent) else {
            return Err(FolderError::Malformed);
        };
        read_list(source, url, &mut folders, &mut parents).await?;
    }
    for (name, _) in FOLDERS {
        // A missing well-known folder (archive on an old mailbox) is fine.
        let Ok(found) = source.fetch(&well_known_url(name)).await else {
            continue;
        };
        if let Some(id) = found.get("id").and_then(Value::as_str)
            && let Some(folder) = folders.iter_mut().find(|f| f.id == id)
        {
            folder.well_known = Some(name.to_owned());
        }
    }
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    struct Pages(HashMap<String, Value>);

    impl PageSource for Pages {
        async fn fetch(&mut self, url: &str) -> Result<Value, FetchError> {
            self.0.get(url).cloned().ok_or(FetchError::Http {
                status: 404,
                code: None,
            })
        }
    }

    #[tokio::test]
    async fn lists_tree_and_names_well_known_folders() -> Result<(), FolderError> {
        let next = format!("{GRAPH_ORIGIN}v1.0/me/mailFolders?$skip=1");
        let mut pages = HashMap::new();
        pages.insert(
            root_url(),
            json!({
                "value": [{ "id": "IN", "displayName": "Inbox", "totalItemCount": 5, "childFolderCount": 1 }],
                "@odata.nextLink": next
            }),
        );
        pages.insert(
            next,
            json!({ "value": [{ "id": "AR", "displayName": "Archive" }] }),
        );
        pages.insert(
            children_url("IN").unwrap_or_default(),
            json!({ "value": [{ "id": "SUB", "displayName": "Banque", "parentFolderId": "IN" }] }),
        );
        pages.insert(well_known_url("inbox"), json!({ "id": "IN" }));
        pages.insert(well_known_url("archive"), json!({ "id": "AR" }));
        let folders = list_all(&mut Pages(pages)).await?;
        assert_eq!(folders.len(), 3);
        assert_eq!(folders[0].well_known.as_deref(), Some("inbox"));
        assert_eq!(folders[0].total, 5);
        assert_eq!(folders[1].well_known.as_deref(), Some("archive"));
        assert_eq!(folders[2].parent_id.as_deref(), Some("IN"));
        Ok(())
    }

    #[test]
    fn odd_parent_ids_are_refused() {
        assert_eq!(children_url("../users"), None);
        assert_eq!(children_url(""), None);
        assert!(children_url("AA+b=").is_some_and(|u| u.contains("AA%2Bb%3D")));
    }
}
