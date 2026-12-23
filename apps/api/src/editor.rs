//! The action sequence: one endpoint that returns the project state, one that
//! applies an operation with undo/redo history.

use axum::extract::{Path, State};
use axum::Json;
use de_core::condition::{self, Group};
use de_core::detection::{self, DetectionRule, Suggestion};
use de_core::intune::{IntuneAppSettings, SETTINGS_KEY};
use de_core::project::{Action, DeploymentType, Project, ProjectSettings, Snapshot};
use de_core::services;
use de_core::validate::{self, Issue};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::Session;
use crate::error::{blocking, ApiError, Result};
use crate::projects::{self, access, open, Access};
use crate::state::App;

const HISTORY_LIMIT: i64 = 100;

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct Sequences {
    pub installation: Vec<Action>,
    pub uninstall: Vec<Action>,
    pub repair: Vec<Action>,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct ProjectState {
    pub id: Uuid,
    /// Send this back with every operation; stale editors get a conflict.
    pub revision: i64,
    pub settings: ProjectSettings,
    pub sequences: Sequences,
    pub issues: Vec<Issue>,
    pub detection: Option<DetectionRule>,
    pub detection_problems: Vec<String>,
    pub suggestions: Vec<Suggestion>,
    pub intune: IntuneAppSettings,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
    /// The step created by the operation, so the editor can select it.
    pub added: Option<i64>,
}

#[derive(Deserialize, ts_rs::TS)]
#[serde(tag = "op", rename_all = "snake_case")]
#[ts(export)]
pub enum Operation {
    Add {
        dt: DeploymentType,
        command: String,
        index: Option<usize>,
        values: Vec<(String, String)>,
    },
    Save {
        action: Action,
    },
    Disable {
        id: i64,
        disabled: bool,
    },
    Remove {
        id: i64,
    },
    Duplicate {
        id: i64,
    },
    Move {
        id: i64,
        dt: DeploymentType,
        index: usize,
    },
    Paste {
        dt: DeploymentType,
        action: Action,
        index: Option<usize>,
    },
    Settings {
        settings: ProjectSettings,
    },
    Detection {
        rule: Option<DetectionRule>,
    },
    Intune {
        app: IntuneAppSettings,
    },
    /// Steps for files that already are in the project, relative to `Files`.
    AddFiles {
        dt: DeploymentType,
        paths: Vec<String>,
    },
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct Apply {
    pub revision: i64,
    pub operation: Operation,
}

fn find(p: &Project, id: i64) -> Result<Action> {
    p.action(id)?.ok_or_else(|| ApiError::Conflict("That step no longer exists.".into()))
}

fn known_command(app: &App, command: &str) -> Result<()> {
    if command != de_core::catalog::CUSTOM_SCRIPT && app.catalog.command(command).is_none() {
        return Err(ApiError::Invalid("Unknown command.".into()));
    }
    Ok(())
}

fn insert(p: &mut Project, dt: DeploymentType, mut a: Action, index: Option<usize>) -> Result<i64> {
    let values: Vec<(&str, &str)> = a.values.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    let id = p.add_action(dt, &a.command, &a.name, &a.description, &values)?;
    a.id = id;
    p.save_action(&a)?;
    if let Some(index) = index {
        p.move_action_to(id, dt, index)?;
    }
    Ok(id)
}

/// Apply one operation; returns the history label and the new step, if any.
fn apply(app: &App, p: &mut Project, op: Operation) -> Result<(String, Option<i64>)> {
    Ok(match op {
        Operation::Add { dt, command, index, values } => {
            known_command(app, &command)?;
            let name = if command == de_core::catalog::CUSTOM_SCRIPT {
                "Custom Script".to_string()
            } else {
                services::new_action_name(&command)
            };
            let description = app.catalog.command(&command).map(|c| c.description.clone()).unwrap_or_default();
            let mut action = Action { command, name: name.clone(), description, values, ..Default::default() };
            services::prepare_for_save(&mut action, &app.catalog);
            let id = insert(p, dt, action, index)?;
            (format!("Add \"{name}\""), Some(id))
        }
        Operation::Save { mut action } => {
            let current = find(p, action.id)?;
            // Command and position are not editable through a save.
            action.command = current.command;
            action.step = current.step;
            action.deployment_type = current.deployment_type;
            services::prepare_for_save(&mut action, &app.catalog);
            p.save_action(&action)?;
            (format!("Edit \"{}\"", action.name), None)
        }
        Operation::Disable { id, disabled } => {
            let a = find(p, id)?;
            p.set_disabled(id, disabled)?;
            (format!("{} \"{}\"", if disabled { "Disable" } else { "Enable" }, a.name), None)
        }
        Operation::Remove { id } => {
            let a = find(p, id)?;
            p.remove_action(id)?;
            (format!("Delete \"{}\"", a.name), None)
        }
        Operation::Duplicate { id } => {
            let a = find(p, id)?;
            let new = p.duplicate_action(id)?;
            (format!("Duplicate \"{}\"", a.name), new)
        }
        Operation::Move { id, dt, index } => {
            let a = find(p, id)?;
            p.move_action_to(id, dt, index)?;
            (format!("Move \"{}\"", a.name), None)
        }
        Operation::Paste { dt, action, index } => {
            known_command(app, &action.command)?;
            let name = action.name.clone();
            let id = insert(p, dt, action, index)?;
            (format!("Paste \"{name}\""), Some(id))
        }
        Operation::Settings { settings } => {
            p.save_settings(&settings)?;
            ("Edit project settings".into(), None)
        }
        Operation::Detection { rule } => {
            DetectionRule::save(p, rule.as_ref())?;
            ("Edit detection rule".into(), None)
        }
        Operation::Intune { app: settings } => {
            p.set_setting(SETTINGS_KEY, &serde_json::to_string(&settings)?)?;
            ("Edit Intune app settings".into(), None)
        }
        Operation::AddFiles { dt, paths } => {
            let mut last = None;
            for relative in &paths {
                let path = crate::files::resolve(&p.files_folder(), relative)?;
                if !path.is_file() {
                    return Err(ApiError::Invalid(format!("{relative} is not in the project's Files folder.")));
                }
                let content = if relative.to_ascii_lowercase().ends_with(".ps1") {
                    Some(de_core::plugins::read_text_file(&path)?)
                } else {
                    None
                };
                let windows = relative.replace('/', "\\");
                let (command, name, values) = services::action_for_file(&windows, content.as_deref());
                let mut action = Action { command, name, values, ..Default::default() };
                services::prepare_for_save(&mut action, &app.catalog);
                last = Some(insert(p, dt, action, None)?);
            }
            ("Add files".into(), last)
        }
    })
}

/// Everything the editor renders.
pub async fn state(app: &App, access: &Access, added: Option<i64>) -> Result<ProjectState> {
    let labels: Vec<(bool, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (redo) redo, label FROM history WHERE project_id = $1 ORDER BY redo, seq DESC",
    )
    .bind(access.id)
    .fetch_all(&app.db)
    .await?;
    let label = |redo: bool| labels.iter().find(|(r, _)| *r == redo).map(|(_, l)| l.clone());
    let (folder, catalog, id, revision) = (access.folder.clone(), app.catalog.clone(), access.id, access.revision);
    let (undo_label, redo_label) = (label(false), label(true));
    blocking(move || {
        let p = open(&folder)?;
        let detection = DetectionRule::load(&p);
        Ok(ProjectState {
            id,
            revision,
            settings: p.settings(),
            sequences: Sequences {
                installation: p.actions(DeploymentType::Installation)?,
                uninstall: p.actions(DeploymentType::Uninstall)?,
                repair: p.actions(DeploymentType::Repair)?,
            },
            issues: validate::validate(&p, &catalog),
            detection_problems: detection.as_ref().map(|d| d.problems()).unwrap_or_default(),
            suggestions: detection::suggest(&p),
            intune: IntuneAppSettings::for_project(&p),
            detection,
            undo_label,
            redo_label,
            added,
        })
    })
    .await
}

pub async fn get(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<Json<ProjectState>> {
    let access = access(&app, &s, id).await?;
    Ok(Json(state(&app, &access, None).await?))
}

async fn bump(app: &App, access: &mut Access, owner: Uuid) -> Result<()> {
    projects::index(app, access.id, owner, &access.folder).await?;
    let (revision,): (i64,) =
        sqlx::query_as("UPDATE projects SET revision = revision + 1 WHERE id = $1 RETURNING revision")
            .bind(access.id)
            .fetch_one(&app.db)
            .await?;
    access.revision = revision;
    Ok(())
}

async fn push_history(app: &App, project: Uuid, redo: bool, label: &str, snapshot: &Snapshot) -> Result<()> {
    sqlx::query("INSERT INTO history (project_id, redo, label, data) VALUES ($1, $2, $3, $4)")
        .bind(project)
        .bind(redo)
        .bind(label)
        .bind(sqlx::types::Json(snapshot))
        .execute(&app.db)
        .await?;
    sqlx::query(
        "DELETE FROM history WHERE project_id = $1 AND redo = $2 AND seq <= \
         (SELECT seq FROM history WHERE project_id = $1 AND redo = $2 ORDER BY seq DESC OFFSET $3 LIMIT 1)",
    )
    .bind(project)
    .bind(redo)
    .bind(HISTORY_LIMIT)
    .execute(&app.db)
    .await?;
    Ok(())
}

pub async fn change(
    State(app): State<App>,
    s: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<Apply>,
) -> Result<Json<ProjectState>> {
    let mut access = access(&app, &s, id).await?;
    if req.revision != access.revision {
        return Err(ApiError::Conflict("The project changed somewhere else. It has been reloaded.".into()));
    }
    let (folder, worker) = (access.folder.clone(), app.clone());
    let (before, changed, label, added) = blocking(move || {
        let mut p = open(&folder)?;
        let before = p.snapshot()?;
        match apply(&worker, &mut p, req.operation) {
            Ok((label, added)) => {
                let changed = p.snapshot()? != before;
                Ok((before, changed, label, added))
            }
            Err(e) => {
                // An operation is all or nothing.
                p.restore(&before)?;
                Err(e)
            }
        }
    })
    .await?;
    if changed {
        push_history(&app, id, false, &label, &before).await?;
        sqlx::query("DELETE FROM history WHERE project_id = $1 AND redo").bind(id).execute(&app.db).await?;
        bump(&app, &mut access, s.user_id).await?;
    }
    Ok(Json(state(&app, &access, added).await?))
}

async fn step_history(app: App, s: Session, id: Uuid, redo: bool) -> Result<Json<ProjectState>> {
    let mut access = access(&app, &s, id).await?;
    let row: Option<(i64, String, sqlx::types::Json<Snapshot>)> = sqlx::query_as(
        "SELECT seq, label, data FROM history WHERE project_id = $1 AND redo = $2 ORDER BY seq DESC LIMIT 1",
    )
    .bind(id)
    .bind(redo)
    .fetch_optional(&app.db)
    .await?;
    let Some((seq, label, snapshot)) = row else { return Ok(Json(state(&app, &access, None).await?)) };
    let folder = access.folder.clone();
    let current = blocking(move || {
        let mut p = open(&folder)?;
        let current = p.snapshot()?;
        p.restore(&snapshot.0)?;
        Ok(current)
    })
    .await?;
    sqlx::query("DELETE FROM history WHERE seq = $1").bind(seq).execute(&app.db).await?;
    push_history(&app, id, !redo, &label, &current).await?;
    bump(&app, &mut access, s.user_id).await?;
    Ok(Json(state(&app, &access, None).await?))
}

pub async fn undo(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<Json<ProjectState>> {
    step_history(app, s, id, false).await
}

pub async fn redo(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<Json<ProjectState>> {
    step_history(app, s, id, true).await
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct ConditionText {
    pub text: String,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct ConditionView {
    pub text: String,
    pub tree: Group,
    pub description: String,
    pub problems: Vec<String>,
}

fn view(text: String, tree: Group) -> ConditionView {
    let problems = tree.leaves().iter().flat_map(|c| c.problems()).collect();
    ConditionView { description: tree.describe(), problems, text, tree }
}

pub async fn parse_condition(_: Session, Json(req): Json<ConditionText>) -> Json<ConditionView> {
    let tree = condition::parse(&req.text);
    Json(view(req.text, tree))
}

pub async fn build_condition(_: Session, Json(tree): Json<Group>) -> Json<ConditionView> {
    Json(view(tree.to_ps(), tree))
}
