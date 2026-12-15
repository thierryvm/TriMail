//! TriMail desktop app: a thin Tauri shell around `trimail-core`.
//!
//! Security (ADR 0003): the web view never sees a token. It calls the
//! commands below, which take plain values and return plain results; every
//! input is checked again on the Rust side.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{Emitter, State};
use trimail::accounts::Account;
use trimail::analysis::{self, Category, Destination, Plan, Rule};
use trimail::backup::BackupProgress;
use trimail::folders::MailFolder;
use trimail::graph_actions::{MailView, MessageText};
use trimail::service::{
    Applied, BackupInfo, Batch, MessageRow, Progress, QuarantineRow, Selection, Service,
    ServiceError, Settings,
};

/// What the app remembers between two commands.
#[derive(Default)]
struct Memory {
    trees: HashMap<String, Vec<MailFolder>>,
    plans: HashMap<String, Plan>,
    /// When each mailbox was last read, and the new mail found then.
    stamps: HashMap<String, Stamp>,
}

/// When a mailbox was read (Unix seconds) and the mail new since the
/// reading before it.
type Stamp = (u64, Option<usize>);

type Shared = Mutex<Memory>;

/// Errors cross the bridge as French text.
#[derive(Debug, Serialize)]
#[serde(transparent)]
struct UiError(String);

impl From<ServiceError> for UiError {
    fn from(err: ServiceError) -> Self {
        Self(err.to_string())
    }
}

fn lost() -> UiError {
    UiError("état interne indisponible ; relance TriMail".to_owned())
}

fn service() -> Result<Service, UiError> {
    Ok(Service::open()?)
}

/// Runs a mailbox job on its own thread with a single-threaded runtime:
/// the core's futures are not `Send`, and a long sync must not hold one
/// of Tauri's workers.
async fn off_thread<T, Fut>(job: impl FnOnce() -> Fut + Send + 'static) -> Result<T, UiError>
where
    T: Send + 'static,
    Fut: std::future::Future<Output = Result<T, UiError>>,
{
    tauri::async_runtime::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| lost())?;
        runtime.block_on(job())
    })
    .await
    .map_err(|_| lost())?
}

/// One sender group as the screen shows it: counts, no message ids.
#[derive(Serialize)]
struct GroupView {
    address: String,
    name: Option<String>,
    addresses: Vec<String>,
    stay_note: Option<String>,
    cleanup: usize,
    category: Category,
    category_label: &'static str,
    reason: String,
    from_rule: bool,
    total: usize,
    unread: usize,
    last_received: Option<String>,
    destination: Option<String>,
    destination_is_new: bool,
    moves: usize,
    /// Where the mail that moves is now: (folder, count), biggest first.
    moves_from: Vec<(String, usize)>,
}

#[derive(Serialize)]
struct CategoryView {
    category: Category,
    label: &'static str,
    count: usize,
}

#[derive(Serialize)]
struct PlanView {
    analysed: usize,
    folders: usize,
    new_folders: Vec<String>,
    move_count: usize,
    cleanup_count: usize,
    by_category: Vec<CategoryView>,
    groups: Vec<GroupView>,
    /// When the mailbox was last read (Unix seconds).
    read_at: Option<u64>,
    /// Mail that arrived since the reading before it.
    new_mails: Option<usize>,
}

const WELL_KNOWN_NAMES: [(&str, &str); 6] = [
    ("inbox", "Boîte de réception"),
    ("archive", "Archive"),
    ("sentitems", "Éléments envoyés"),
    ("drafts", "Brouillons"),
    ("junkemail", "Courrier indésirable"),
    ("deleteditems", "Éléments supprimés"),
];

fn view(plan: &Plan, tree: &[MailFolder], stamp: Option<Stamp>) -> PlanView {
    let paths = analysis::folder_paths(tree);
    let name_of = |id: &str| -> String {
        if let Some((_, n)) = WELL_KNOWN_NAMES.iter().find(|(w, _)| *w == id) {
            return (*n).to_owned();
        }
        match tree.iter().find(|f| f.id == id) {
            Some(f) => match f.well_known.as_deref() {
                Some(w) => WELL_KNOWN_NAMES
                    .iter()
                    .find(|(k, _)| *k == w)
                    .map_or_else(|| f.name.clone(), |(_, n)| (*n).to_owned()),
                None => paths
                    .get(id)
                    .map_or_else(|| f.name.clone(), |(p, _)| p.clone()),
            },
            None => "un autre dossier".to_owned(),
        }
    };
    let folders = tree.len();
    PlanView {
        read_at: stamp.map(|s| s.0),
        new_mails: stamp.and_then(|s| s.1),
        analysed: plan.analysed,
        folders,
        new_folders: plan.new_folders.clone(),
        move_count: plan.move_count,
        cleanup_count: plan.cleanup_count,
        by_category: plan
            .by_category
            .iter()
            .map(|(category, count)| CategoryView {
                category: *category,
                label: category.label(),
                count: *count,
            })
            .collect(),
        groups: plan
            .groups
            .iter()
            .map(|g| GroupView {
                address: g.address.clone(),
                name: g.name.clone(),
                addresses: g.addresses.iter().take(5).cloned().collect(),
                stay_note: g.stay_note.clone(),
                cleanup: g.cleanup.len(),
                category: g.category,
                category_label: g.category.label(),
                reason: g.reason.clone(),
                from_rule: g.from_rule,
                total: g.total,
                unread: g.unread,
                last_received: g.last_received.clone(),
                destination: g.destination.as_ref().map(|d| d.name().to_owned()),
                destination_is_new: matches!(g.destination, Some(Destination::New { .. })),
                moves: g.moves.len(),
                moves_from: {
                    let mut tally: Vec<(String, usize)> = Vec::new();
                    for m in &g.moves {
                        let name = name_of(&m.from_folder);
                        match tally.iter_mut().find(|(n, _)| *n == name) {
                            Some((_, c)) => *c += 1,
                            None => tally.push((name, 1)),
                        }
                    }
                    tally.sort_by_key(|t| std::cmp::Reverse(t.1));
                    tally
                },
            })
            .collect(),
    }
}

#[tauri::command]
fn accounts() -> Result<Vec<Account>, UiError> {
    Ok(service()?.accounts()?)
}

#[tauri::command]
async fn login() -> Result<Account, UiError> {
    off_thread(|| async { Ok(service()?.login(None).await?) }).await
}

/// Reads what changed in the mailbox since last time, then analyses it.
/// Progress goes out as `progress` events.
#[tauri::command]
async fn analyse(
    app: tauri::AppHandle,
    memory: State<'_, Shared>,
    account: String,
) -> Result<PlanView, UiError> {
    let id = account.clone();
    let done = off_thread(move || async move {
        let svc = service()?;
        Ok(svc
            .analyse(&id, &analysis::today_iso(), |p: Progress| {
                let _ = app.emit("progress", p);
            })
            .await?)
    })
    .await?;
    keep(&memory, account, done)
}

/// The last analysis, rebuilt offline at launch; `None` before the first.
#[tauri::command]
fn resume(memory: State<'_, Shared>, account: String) -> Result<Option<PlanView>, UiError> {
    match service()?.last_analysis(&account, &analysis::today_iso())? {
        Some(done) => Ok(Some(keep(&memory, account, done)?)),
        None => Ok(None),
    }
}

/// Puts an analysis in memory and returns what the screen shows.
fn keep(
    memory: &State<'_, Shared>,
    account: String,
    done: trimail::service::Analysis,
) -> Result<PlanView, UiError> {
    let stamp = (done.at, done.new_mails);
    let shown = view(&done.plan, &done.tree, Some(stamp));
    let mut mem = memory.lock().map_err(|_| lost())?;
    mem.trees.insert(account.clone(), done.tree);
    mem.plans.insert(account.clone(), done.plan);
    mem.stamps.insert(account, stamp);
    Ok(shown)
}

/// Recomputes the plan from the cache (after a rule changed), offline.
#[tauri::command]
fn replan(memory: State<'_, Shared>, account: String) -> Result<PlanView, UiError> {
    let svc = service()?;
    let mut mem = memory.lock().map_err(|_| lost())?;
    let tree = mem.trees.get(&account).cloned().unwrap_or_default();
    let plan = svc.plan(&account, &tree, &analysis::today_iso())?;
    let shown = view(&plan, &tree, mem.stamps.get(&account).copied());
    mem.plans.insert(account, plan);
    Ok(shown)
}

#[tauri::command]
async fn apply(
    app: tauri::AppHandle,
    memory: State<'_, Shared>,
    account: String,
    senders: Vec<String>,
    trash: Vec<String>,
) -> Result<Applied, UiError> {
    let odd = |list: &[String]| list.len() > 100_000 || list.iter().any(|s| s.len() > 320);
    if odd(&senders) || odd(&trash) {
        return Err(UiError("sélection invalide".to_owned()));
    }
    let (plan, tree) = {
        let mem = memory.lock().map_err(|_| lost())?;
        let plan = mem
            .plans
            .get(&account)
            .cloned()
            .ok_or_else(|| UiError("lance d'abord l'analyse".to_owned()))?;
        (plan, mem.trees.get(&account).cloned().unwrap_or_default())
    };
    let selection = Selection { senders, trash };
    let id = account.clone();
    let (applied, tree) = off_thread(move || async move {
        let svc = service()?;
        let applied = svc
            .apply(&id, &plan, &selection, &tree, |p: Progress| {
                let _ = app.emit("progress", p);
            })
            .await?;
        // A folder may have been created: the next plan, and the next
        // launch, must know it.
        let tree = svc.folder_tree(&id).await.unwrap_or(tree);
        let _ = svc.keep_tree(&id, &tree);
        Ok((applied, tree))
    })
    .await?;
    memory
        .lock()
        .map_err(|_| lost())?
        .trees
        .insert(account, tree);
    Ok(applied)
}

/// The folder tree of `account`: the one in memory when it knows the
/// quarantine folder, otherwise a fresh one from Outlook (after a restart).
async fn known_tree(memory: &State<'_, Shared>, account: &str) -> Result<Vec<MailFolder>, UiError> {
    let cached = memory
        .lock()
        .map_err(|_| lost())?
        .trees
        .get(account)
        .cloned();
    if let Some(tree) = cached
        && tree.iter().any(|f| f.name == trimail::service::QUARANTINE)
    {
        return Ok(tree);
    }
    let id = account.to_owned();
    let tree = off_thread(move || async move { Ok(service()?.folder_tree(&id).await?) }).await?;
    memory
        .lock()
        .map_err(|_| lost())?
        .trees
        .insert(account.to_owned(), tree.clone());
    Ok(tree)
}

/// The quarantine folder's mail.
#[tauri::command]
async fn quarantine(
    memory: State<'_, Shared>,
    account: String,
) -> Result<Vec<QuarantineRow>, UiError> {
    let tree = known_tree(&memory, &account).await?;
    Ok(service()?.quarantine(&account, &tree)?)
}

/// Puts quarantined mail back where it came from; `ids` empty means all.
#[tauri::command]
async fn release(
    app: tauri::AppHandle,
    memory: State<'_, Shared>,
    account: String,
    ids: Vec<String>,
) -> Result<Applied, UiError> {
    if ids.len() > 100_000 || ids.iter().any(|i| i.len() > 512) {
        return Err(UiError("sélection invalide".to_owned()));
    }
    let tree = known_tree(&memory, &account).await?;
    off_thread(move || async move {
        Ok(service()?
            .release(&account, &tree, &ids, |p: Progress| {
                let _ = app.emit("progress", p);
            })
            .await?)
    })
    .await
}

/// Empties the quarantine into Outlook's Deleted Items, after Thierry
/// confirmed it in the app.
#[tauri::command]
async fn empty_quarantine(
    app: tauri::AppHandle,
    memory: State<'_, Shared>,
    account: String,
) -> Result<Applied, UiError> {
    let tree = known_tree(&memory, &account).await?;
    off_thread(move || async move {
        Ok(service()?
            .empty_quarantine(&account, &tree, |p: Progress| {
                let _ = app.emit("progress", p);
            })
            .await?)
    })
    .await
}

/// One of Thierry's folders, for the "Corriger" menu.
#[derive(Serialize)]
struct FolderView {
    /// Full path, `Parent / Child`.
    path: String,
    /// Its own name, what a rule stores.
    name: String,
    total: u64,
}

#[tauri::command]
fn folders(memory: State<'_, Shared>, account: String) -> Result<Vec<FolderView>, UiError> {
    let mem = memory.lock().map_err(|_| lost())?;
    let tree = mem.trees.get(&account).cloned().unwrap_or_default();
    let paths = analysis::folder_paths(&tree);
    let mut list: Vec<FolderView> = tree
        .iter()
        .filter(|f| f.well_known.is_none() || f.well_known.as_deref() == Some("archive"))
        .filter(|f| f.name != trimail::service::QUARANTINE)
        .map(|f| FolderView {
            path: paths
                .get(&f.id)
                .map_or_else(|| f.name.clone(), |(p, _)| p.clone()),
            name: f.name.clone(),
            total: f.total,
        })
        .collect();
    list.sort_by_key(|f| f.path.to_lowercase());
    Ok(list)
}

#[tauri::command]
fn messages(
    memory: State<'_, Shared>,
    account: String,
    group: String,
) -> Result<Vec<MessageRow>, UiError> {
    if group.len() > 320 {
        return Err(UiError("expéditeur invalide".to_owned()));
    }
    let (plan, tree) = {
        let mem = memory.lock().map_err(|_| lost())?;
        (
            mem.plans.get(&account).cloned(),
            mem.trees.get(&account).cloned().unwrap_or_default(),
        )
    };
    Ok(service()?.messages_of(&account, &group, plan.as_ref(), &tree)?)
}

#[tauri::command]
async fn open_message(account: String, id: String) -> Result<MessageText, UiError> {
    if id.len() > 512 {
        return Err(UiError("mail invalide".to_owned()));
    }
    off_thread(move || async move { Ok(service()?.open_message(&account, &id).await?) }).await
}

/// One mail with its layout, cleaned (ADR 0015).
#[tauri::command]
async fn read_mail(account: String, id: String) -> Result<MailView, UiError> {
    if id.len() > 512 {
        return Err(UiError("mail invalide".to_owned()));
    }
    off_thread(move || async move { Ok(service()?.read_mail(&account, &id).await?) }).await
}

/// Opens a mail in Outlook on the web, in the default browser. Only an
/// Outlook address is accepted, never one written by a mail.
#[tauri::command]
fn open_in_outlook(url: String) -> Result<(), UiError> {
    if !trimail::mail_view::is_outlook_link(&url) {
        return Err(UiError("lien Outlook invalide".to_owned()));
    }
    let mut command = if cfg!(windows) {
        // `explorer` hands an https address to the default browser.
        std::process::Command::new("explorer")
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    command
        .arg(&url)
        .spawn()
        .map(|_| ())
        .map_err(|_| UiError("impossible d'ouvrir le navigateur".to_owned()))
}

#[tauri::command]
fn export_report(memory: State<'_, Shared>, account: String) -> Result<String, UiError> {
    let (plan, tree) = {
        let mem = memory.lock().map_err(|_| lost())?;
        let plan = mem
            .plans
            .get(&account)
            .cloned()
            .ok_or_else(|| UiError("lance d'abord l'analyse".to_owned()))?;
        (plan, mem.trees.get(&account).cloned().unwrap_or_default())
    };
    let path = service()?.export_report(&account, &plan, &tree, &analysis::today_iso())?;
    Ok(path.display().to_string())
}

#[tauri::command]
fn history() -> Result<Vec<Batch>, UiError> {
    Ok(service()?.history()?)
}

#[tauri::command]
async fn undo(account: String, at: u64) -> Result<Applied, UiError> {
    off_thread(move || async move { Ok(service()?.undo(&account, at).await?) }).await
}

#[tauri::command]
fn rules() -> Result<Vec<Rule>, UiError> {
    Ok(service()?.rules()?)
}

#[tauri::command]
fn add_rule(rule: Rule) -> Result<Vec<Rule>, UiError> {
    Ok(service()?.add_rule(rule)?)
}

#[tauri::command]
fn remove_rule(sender: String) -> Result<Vec<Rule>, UiError> {
    Ok(service()?.remove_rule(&sender)?)
}

/// One folder of the "État de ma boîte" tree.
#[derive(Serialize)]
struct TreeRow {
    id: String,
    name: String,
    path: String,
    depth: usize,
    total: u64,
    unread: u64,
    /// `inbox`, `archive`... for Outlook's own folders.
    well_known: Option<String>,
}

/// The tree in Outlook's order: Outlook's own folders first, then
/// Thierry's, children under their parent.
fn tree_rows(tree: &[MailFolder]) -> Vec<TreeRow> {
    let ids: std::collections::HashSet<&str> = tree.iter().map(|f| f.id.as_str()).collect();
    let mut rows = Vec::new();
    let order = |list: &mut Vec<&MailFolder>| {
        list.sort_by(|a, b| {
            b.well_known
                .is_some()
                .cmp(&a.well_known.is_some())
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    };
    let mut roots: Vec<&MailFolder> = tree
        .iter()
        .filter(|f| f.parent_id.as_deref().is_none_or(|p| !ids.contains(p)))
        .collect();
    order(&mut roots);
    let mut stack: Vec<(&MailFolder, usize, String)> = roots
        .into_iter()
        .rev()
        .map(|f| (f, 0, f.name.clone()))
        .collect();
    while let Some((folder, depth, path)) = stack.pop() {
        if rows.len() > trimail::folders::MAX_FOLDERS {
            break;
        }
        let mut children: Vec<&MailFolder> = tree
            .iter()
            .filter(|f| f.parent_id.as_deref() == Some(folder.id.as_str()))
            .collect();
        order(&mut children);
        if depth < 32 {
            for child in children.into_iter().rev() {
                stack.push((child, depth + 1, format!("{path} / {}", child.name)));
            }
        }
        rows.push(TreeRow {
            id: folder.id.clone(),
            name: folder.name.clone(),
            path,
            depth,
            total: folder.total,
            unread: folder.unread,
            well_known: folder.well_known.clone(),
        });
    }
    rows
}

/// Reads the folder tree (quick: no mail is read).
#[tauri::command]
async fn mailbox(memory: State<'_, Shared>, account: String) -> Result<Vec<TreeRow>, UiError> {
    let id = account.clone();
    let tree = off_thread(move || async move { Ok(service()?.folder_tree(&id).await?) }).await?;
    let rows = tree_rows(&tree);
    let mut mem = memory.lock().map_err(|_| lost())?;
    mem.trees.insert(account, tree);
    Ok(rows)
}

/// Settings and the state of the backup of `account`.
#[derive(Serialize)]
struct BackupView {
    settings: Settings,
    location: Option<String>,
    last: Option<BackupInfo>,
}

#[tauri::command]
fn backup_state(account: String) -> Result<BackupView, UiError> {
    let svc = service()?;
    Ok(BackupView {
        settings: svc.settings()?,
        location: svc
            .backup_location(&account)?
            .map(|p| p.display().to_string()),
        last: svc.backup_info(&account)?,
    })
}

/// Lets Thierry choose the backup folder with Windows' own folder picker.
/// Returns `None` when he closes it without choosing.
#[tauri::command]
async fn pick_backup_dir() -> Result<Option<Settings>, UiError> {
    let chosen = tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("Où ranger les sauvegardes de TriMail ?")
            .pick_folder()
    })
    .await
    .map_err(|_| lost())?;
    match chosen {
        Some(dir) => Ok(Some(service()?.set_backup_dir(&dir)?)),
        None => Ok(None),
    }
}

/// Saves the whole mailbox as `.eml` files. Progress goes out as
/// `backup-progress` events.
#[tauri::command]
async fn backup(app: tauri::AppHandle, account: String) -> Result<BackupInfo, UiError> {
    off_thread(move || async move {
        Ok(service()?
            .backup(&account, |p: BackupProgress| {
                let _ = app.emit("backup-progress", p);
            })
            .await?)
    })
    .await
}

/// Opens the backup folder in the file explorer. The path comes from the
/// settings, never from the web view.
#[tauri::command]
fn open_backup_dir(account: String) -> Result<(), UiError> {
    let Some(dir) = service()?.backup_location(&account)? else {
        return Err(UiError(
            "choisis d'abord un dossier de sauvegarde".to_owned(),
        ));
    };
    std::fs::create_dir_all(&dir).map_err(|_| UiError("dossier inaccessible".to_owned()))?;
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|_| UiError("impossible d'ouvrir le dossier".to_owned()))
}

/// This TriMail's version.
#[tauri::command]
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// A newer TriMail, as the release page describes it.
#[derive(Serialize)]
struct UpdateView {
    version: String,
    current: String,
    notes: Option<String>,
}

/// Asks the release page whether a newer, signed TriMail exists.
/// `None` when this one is the latest, or when the page cannot be read
/// (no network): the app simply carries on.
#[tauri::command]
async fn check_update(app: tauri::AppHandle) -> Result<Option<UpdateView>, UiError> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app
        .updater()
        .map_err(|_| UiError("vérification des mises à jour indisponible".to_owned()))?;
    match updater.check().await {
        Ok(Some(update)) => Ok(Some(UpdateView {
            version: update.version.clone(),
            current: update.current_version.clone(),
            notes: update.body.clone(),
        })),
        Ok(None) | Err(_) => Ok(None),
    }
}

/// Progress of an update download.
#[derive(Clone, Serialize)]
struct UpdateProgress {
    done: u64,
    total: Option<u64>,
}

/// Downloads the update, checks its signature, installs it and restarts
/// TriMail. A file whose signature does not match TriMail's public key is
/// refused.
#[tauri::command]
async fn install_update(app: tauri::AppHandle) -> Result<(), UiError> {
    use tauri_plugin_updater::UpdaterExt;
    let failed =
        || UiError("la mise à jour n'a pas pu être installée ; réessaie plus tard".to_owned());
    let update = app
        .updater()
        .map_err(|_| failed())?
        .check()
        .await
        .map_err(|_| failed())?
        .ok_or_else(|| UiError("tu as déjà la dernière version".to_owned()))?;
    let mut done: u64 = 0;
    let emitter = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                done = done.saturating_add(chunk as u64);
                let _ = emitter.emit("update-progress", UpdateProgress { done, total });
            },
            || {},
        )
        .await
        .map_err(|_| failed())?;
    app.restart();
}

fn main() {
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Shared::default())
        .invoke_handler(tauri::generate_handler![
            accounts,
            login,
            analyse,
            resume,
            replan,
            apply,
            folders,
            messages,
            open_message,
            read_mail,
            open_in_outlook,
            export_report,
            history,
            undo,
            rules,
            add_rule,
            remove_rule,
            mailbox,
            backup_state,
            pick_backup_dir,
            backup,
            open_backup_dir,
            check_update,
            install_update,
            app_version,
            quarantine,
            release,
            empty_quarantine
        ])
        .run(tauri::generate_context!());
    if let Err(err) = built {
        eprintln!("TriMail n'a pas pu démarrer : {err}");
        std::process::exit(1);
    }
}
