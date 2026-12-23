//! Project index, ownership and access to a project's folder.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::Json;
use de_core::project::{keys, Project, DATABASE_FILE};
use de_core::services::{self, Source};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::Session;
use crate::error::{blocking, ApiError, Result};
use crate::state::App;

#[derive(Serialize, sqlx::FromRow, ts_rs::TS)]
#[ts(export)]
pub struct ProjectSummary {
    pub id: Uuid,
    pub name: String,
    pub app_name: String,
    pub app_version: String,
    pub updated_at: String,
}

/// Proof that the signed-in user owns the project, plus the lock on its folder.
pub struct Access {
    pub id: Uuid,
    pub folder: std::path::PathBuf,
    pub revision: i64,
    _lock: tokio::sync::OwnedMutexGuard<()>,
}

/// Every project handler goes through here; other users' projects look absent.
pub async fn access(app: &App, session: &Session, id: Uuid) -> Result<Access> {
    let owned = || {
        sqlx::query_as::<_, (i64,)>("SELECT revision FROM projects WHERE id = $1 AND owner_id = $2")
            .bind(id)
            .bind(session.user_id)
            .fetch_optional(&app.db)
    };
    // Ownership first: unknown IDs never create a lock or wait for one.
    owned().await?.ok_or(ApiError::NotFound)?;
    let lock = app.project_lock(id).lock_owned().await;
    let (revision,) = owned().await?.ok_or(ApiError::NotFound)?;
    Ok(Access { id, folder: app.projects_dir().join(id.to_string()), revision, _lock: lock })
}

pub fn open(folder: &std::path::Path) -> Result<Project> {
    Ok(Project::open(&folder.join(DATABASE_FILE))?)
}

/// Copy the searchable fields of a project into the index.
pub async fn index(app: &App, id: Uuid, owner: Uuid, folder: &std::path::Path) -> Result<ProjectSummary> {
    let folder = folder.to_path_buf();
    let (name, app_name, app_version) = blocking(move || {
        let p = open(&folder)?;
        let name = p.setting(keys::PROJECT_NAME).trim();
        let name = if name.is_empty() { "Untitled project" } else { name };
        Ok((name.to_string(), p.setting(keys::APP_NAME).to_string(), p.setting(keys::APP_VERSION).to_string()))
    })
    .await?;
    Ok(sqlx::query_as(
        "INSERT INTO projects (id, owner_id, name, app_name, app_version) VALUES ($1, $2, $3, $4, $5) \
         ON CONFLICT (id) DO UPDATE SET name = $3, app_name = $4, app_version = $5, updated_at = now() \
         RETURNING id, name, app_name, app_version, to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at",
    )
    .bind(id)
    .bind(owner)
    .bind(name)
    .bind(app_name)
    .bind(app_version)
    .fetch_one(&app.db)
    .await?)
}

pub async fn list(State(app): State<App>, s: Session) -> Result<Json<Vec<ProjectSummary>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT id, name, app_name, app_version, to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at \
             FROM projects WHERE owner_id = $1 ORDER BY projects.updated_at DESC",
        )
        .bind(s.user_id)
        .fetch_all(&app.db)
        .await?,
    ))
}

#[derive(Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
#[ts(export)]
pub enum CreateProject {
    Blank {
        name: String,
    },
    /// Copy of the bundled demo project.
    Demo,
    /// From an uploaded `.exe` or `.msi`.
    Installer {
        name: String,
        upload: Uuid,
    },
    /// From an uploaded project `.zip` or project `.db`.
    Import {
        upload: Uuid,
    },
}

/// Create the folder with `build`, then add it to the index. The folder is
/// removed again if anything fails.
pub async fn create_with(
    app: &App,
    session: &Session,
    build: impl FnOnce(&std::path::Path) -> Result<()> + Send + 'static,
) -> Result<ProjectSummary> {
    let id = Uuid::new_v4();
    let folder = app.projects_dir().join(id.to_string());
    let dir = folder.clone();
    let built = blocking(move || build(&dir)).await;
    let result = match built {
        Ok(()) => index(app, id, session.user_id, &folder).await,
        Err(e) => Err(e),
    };
    if result.is_err() {
        let _ = tokio::fs::remove_dir_all(&folder).await;
    }
    result
}

pub async fn create(
    State(app): State<App>,
    s: Session,
    Json(req): Json<CreateProject>,
) -> Result<Json<ProjectSummary>> {
    let _permit = app.heavy.clone().acquire_owned().await.map_err(anyhow::Error::from)?;
    let paths = app.paths.clone();
    let summary = match req {
        CreateProject::Blank { name } => {
            create_with(&app, &s, move |folder| {
                services::create_project(&paths, folder, &name, Source::Blank)?;
                Ok(())
            })
            .await?
        }
        CreateProject::Demo => {
            create_with(&app, &s, move |folder| {
                de_core::project::copy_dir_all(&paths.psadt_framework(), folder)?;
                de_core::project::copy_dir_all(&paths.demo_project(), folder)?;
                Ok(())
            })
            .await?
        }
        CreateProject::Installer { name, upload } => {
            let file = crate::uploads::take(&app, &s, upload).await?;
            create_with(&app, &s, move |folder| crate::imports::from_installer(&paths, folder, &name, file)).await?
        }
        CreateProject::Import { upload } => {
            let file = crate::uploads::take(&app, &s, upload).await?;
            create_with(&app, &s, move |folder| crate::imports::from_project_file(&paths, folder, file)).await?
        }
    };
    Ok(Json(summary))
}

pub async fn duplicate(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<Json<ProjectSummary>> {
    let source = access(&app, &s, id).await?;
    let _permit = app.heavy.clone().acquire_owned().await.map_err(anyhow::Error::from)?;
    let from = source.folder.clone();
    let summary = create_with(&app, &s, move |folder| {
        de_core::project::copy_dir_all(&from, folder)?;
        let mut p = open(folder)?;
        let name = format!("{} (copy)", p.display_name());
        p.set_setting(keys::PROJECT_NAME, &name)?;
        Ok(())
    })
    .await?;
    Ok(Json(summary))
}

pub async fn delete(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<()> {
    let project = access(&app, &s, id).await?;
    sqlx::query("DELETE FROM projects WHERE id = $1 AND owner_id = $2")
        .bind(id)
        .bind(s.user_id)
        .execute(&app.db)
        .await?;
    tokio::fs::remove_dir_all(&project.folder).await?;
    tracing::info!(project = %id, "project deleted");
    Ok(())
}

/// The whole project as a zip, including the editor database.
pub async fn export(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<Response> {
    let project = access(&app, &s, id).await?;
    let work = app.work_dir().join(Uuid::new_v4().to_string());
    let folder = project.folder.clone();
    let out = work.clone();
    let _permit = app.heavy.clone().acquire_owned().await.map_err(anyhow::Error::from)?;
    let zip = blocking(move || {
        let name = crate::files::safe_file_name(&open(&folder)?.display_name());
        std::fs::create_dir_all(&out)?;
        let zip = out.join(format!("{name}.zip"));
        de_core::intunewin::zip_project(&folder, &zip)?;
        Ok(zip)
    })
    .await?;
    let response = crate::files::attachment(&zip).await;
    // The open file handle keeps the data readable.
    let _ = tokio::fs::remove_dir_all(&work).await;
    response
}
