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
use trimail::folders::MailFolder;
use trimail::service::{Applied, Batch, Progress, Selection, Service, ServiceError};

/// What the app remembers between two commands.
#[derive(Default)]
struct Memory {
    trees: HashMap<String, Vec<MailFolder>>,
    plans: HashMap<String, Plan>,
}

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
}

fn view(plan: &Plan, folders: usize) -> PlanView {
    PlanView {
        analysed: plan.analysed,
        folders,
        new_folders: plan.new_folders.clone(),
        move_count: plan.move_count,
        cleanup_count: plan.optional_cleanup.len(),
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

/// Reads the whole mailbox, then analyses it. Progress goes out as
/// `progress` events.
#[tauri::command]
async fn analyse(
    app: tauri::AppHandle,
    memory: State<'_, Shared>,
    account: String,
) -> Result<PlanView, UiError> {
    let id = account.clone();
    let (tree, plan) = off_thread(move || async move {
        let svc = service()?;
        let tree = svc
            .refresh(&id, |p: Progress| {
                let _ = app.emit("progress", p);
            })
            .await?;
        let plan = svc.plan(&id, &tree, &analysis::today_iso())?;
        Ok((tree, plan))
    })
    .await?;
    let shown = view(&plan, tree.len());
    let mut mem = memory.lock().map_err(|_| lost())?;
    mem.trees.insert(account.clone(), tree);
    mem.plans.insert(account, plan);
    Ok(shown)
}

/// Recomputes the plan from the cache (after a rule changed), offline.
#[tauri::command]
fn replan(memory: State<'_, Shared>, account: String) -> Result<PlanView, UiError> {
    let svc = service()?;
    let mut mem = memory.lock().map_err(|_| lost())?;
    let tree = mem.trees.get(&account).cloned().unwrap_or_default();
    let plan = svc.plan(&account, &tree, &analysis::today_iso())?;
    let shown = view(&plan, tree.len());
    mem.plans.insert(account, plan);
    Ok(shown)
}

#[tauri::command]
async fn apply(
    app: tauri::AppHandle,
    memory: State<'_, Shared>,
    account: String,
    senders: Vec<String>,
    cleanup: bool,
) -> Result<Applied, UiError> {
    if senders.len() > 100_000 || senders.iter().any(|s| s.len() > 320) {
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
    let selection = Selection { senders, cleanup };
    off_thread(move || async move {
        Ok(service()?
            .apply(&account, &plan, &selection, &tree, |p: Progress| {
                let _ = app.emit("progress", p);
            })
            .await?)
    })
    .await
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

fn main() {
    let built = tauri::Builder::default()
        .manage(Shared::default())
        .invoke_handler(tauri::generate_handler![
            accounts,
            login,
            analyse,
            replan,
            apply,
            history,
            undo,
            rules,
            add_rule,
            remove_rule
        ])
        .run(tauri::generate_context!());
    if let Err(err) = built {
        eprintln!("TriMail n'a pas pu démarrer : {err}");
        std::process::exit(1);
    }
}
