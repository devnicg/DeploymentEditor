//! WinGet: search the community source index, read a manifest and create a
//! project from a verified installer.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, bail, Context};
use axum::extract::{Query, State};
use axum::Json;
use de_core::services;
use de_core::winget::{self, Hit, Manifest};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::Session;
use crate::error::{blocking, ApiError, Result};
use crate::jobs::JobStatus;
use crate::state::App;

const INDEX_AGE: Duration = Duration::from_secs(6 * 3600);

/// Fetch the source index (a zip holding a SQLite database) when it is stale.
async fn index(app: &App) -> Result<PathBuf> {
    let db = app.config.data_dir.join("winget-index.db");
    let lock = app.project_lock(Uuid::nil());
    let _guard = lock.lock().await;
    let fresh = std::fs::metadata(&db)
        .and_then(|m| m.modified())
        .is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < INDEX_AGE);
    if !fresh {
        let msix = db.with_extension("msix");
        let fetched = async {
            crate::fetch::download(&app.config.winget_index_url, &msix, 200 << 20, |_, _| true).await?;
            let (msix, db) = (msix.clone(), db.clone());
            tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                let mut zip = zip::ZipArchive::new(std::fs::File::open(&msix)?)?;
                let entry = zip.by_name("Public/index.db").context("unexpected index layout")?;
                let part = db.with_extension("part");
                std::io::copy(&mut std::io::Read::take(entry, 1 << 30), &mut std::fs::File::create(&part)?)?;
                std::fs::rename(part, db)?;
                Ok(())
            })
            .await??;
            anyhow::Ok(())
        }
        .await;
        let _ = tokio::fs::remove_file(&msix).await;
        if let Err(e) = fetched {
            tracing::warn!(error = %format!("{e:#}"), "WinGet index refresh failed");
            // An older index is better than none.
            if !db.is_file() {
                return Err(ApiError::Unavailable("The WinGet catalog can't be loaded right now.".into()));
            }
        }
    }
    Ok(db)
}

fn search_index(db: &Path, query: &str) -> anyhow::Result<Vec<Hit>> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let like = format!("%{}%", query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let mut stmt = conn.prepare(
        "SELECT name, id, latest_version FROM packages \
         WHERE name LIKE ?1 ESCAPE '\\' OR id LIKE ?1 ESCAPE '\\' OR IFNULL(moniker,'') LIKE ?1 ESCAPE '\\' \
         ORDER BY (lower(IFNULL(moniker,'')) = lower(?2) OR lower(name) = lower(?2)) DESC, length(name), name LIMIT 100",
    )?;
    let rows = stmt.query_map(rusqlite::params![like, query], |r| {
        Ok(Hit { name: r.get(0)?, id: r.get(1)?, version: r.get(2)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Deserialize)]
pub struct Search {
    q: String,
}

pub async fn search(State(app): State<App>, _: Session, Query(s): Query<Search>) -> Result<Json<Vec<Hit>>> {
    let q = s.q.trim().to_string();
    if q.chars().count() < 2 || q.len() > 100 {
        return Ok(Json(Vec::new()));
    }
    let db = index(&app).await?;
    blocking(move || Ok(Json(search_index(&db, &q)?))).await
}

/// Package identifiers and versions end up in a URL path.
fn valid(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 128
        && !part.starts_with('.')
        && !part.contains("..")
        && part.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
}

async fn manifest_for(app: &App, id: &str, version: &str) -> Result<Manifest> {
    if !valid(id) || !valid(version) {
        return Err(ApiError::Invalid("Unknown package.".into()));
    }
    let file = app.work_dir().join(format!("manifest-{}", Uuid::new_v4()));
    let fetched = crate::fetch::download(&winget::manifest_url(id, version), &file, 1 << 20, |_, _| true).await;
    let text = tokio::fs::read_to_string(&file).await;
    let _ = tokio::fs::remove_file(&file).await;
    if let Err(e) = fetched {
        tracing::warn!(error = %format!("{e:#}"), "manifest download failed");
        return Err(ApiError::Unavailable("The package manifest can't be downloaded.".into()));
    }
    let mut manifest = winget::parse_installer_manifest(&text?);
    if manifest.id.is_empty() {
        manifest.id = id.to_string();
    }
    if manifest.version.is_empty() {
        manifest.version = version.to_string();
    }
    Ok(manifest)
}

#[derive(Deserialize)]
pub struct Package {
    id: String,
    version: String,
}

pub async fn manifest(State(app): State<App>, _: Session, Query(p): Query<Package>) -> Result<Json<Manifest>> {
    Ok(Json(manifest_for(&app, &p.id, &p.version).await?))
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct WingetImport {
    pub id: String,
    pub version: String,
    pub installer: usize,
}

/// Download the installer, verify its hash and create the project. The job's
/// final message is the new project's ID.
pub async fn import(State(app): State<App>, s: Session, Json(req): Json<WingetImport>) -> Result<Json<JobStatus>> {
    let manifest = manifest_for(&app, &req.id, &req.version).await?;
    let file_name = services::winget_file_name(&manifest, req.installer).map_err(ApiError::invalid)?;
    let installer = manifest.installers[req.installer].clone();
    if !winget::is_sha256_hex(&installer.sha256) {
        return Err(ApiError::Invalid("The manifest has no SHA-256 hash, so the download can't be verified.".into()));
    }
    let (worker, runtime, user) = (app.clone(), tokio::runtime::Handle::current(), s.clone());
    // One import per user at a time.
    let status = app.jobs.start(&app, s.user_id, s.user_id, "Downloading the installer", move |job| {
        let work = worker.work_dir().join(job.id().to_string());
        std::fs::create_dir_all(&work)?;
        let part = work.join(&file_name);
        runtime.block_on(crate::fetch::download(
            &installer.url,
            &part,
            worker.config.max_upload_bytes,
            |done, total| {
                let fraction = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                job.progress(fraction * 0.9, format!("Downloading the installer ({} MB)", done >> 20));
                !job.cancelled()
            },
        ))?;
        job.progress(0.92, "Verifying the download");
        winget::verify_installer_sha256(&part, &installer.sha256)?;
        job.progress(0.95, "Creating the project");
        let paths = worker.paths.clone();
        let created = runtime
            .block_on(crate::projects::create_with(&worker, &user, move |folder| {
                let project = services::create_winget_project(&paths, folder, &manifest, req.installer)?;
                let files = project.files_folder();
                std::fs::create_dir_all(&files)?;
                std::fs::rename(&part, files.join(&file_name))?;
                Ok(())
            }))
            .map_err(|e| anyhow!("{e}"));
        let _ = std::fs::remove_dir_all(&work);
        let Ok(project) = created else { bail!("The project could not be created.") };
        Ok(project.id.to_string())
    });
    Ok(Json(status))
}

#[cfg(test)]
mod tests {
    #[test]
    fn identifiers_are_restricted() {
        assert!(super::valid("7zip.7zip"));
        assert!(super::valid("24.09+1"));
        for bad in ["", "..", "a/../b", "a b", "x?y", ".hidden"] {
            assert!(!super::valid(bad), "{bad}");
        }
    }
}
