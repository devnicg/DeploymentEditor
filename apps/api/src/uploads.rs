//! Resumable uploads: create, send chunks at an offset, then consume.

use std::path::PathBuf;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::Json;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::auth::Session;
use crate::error::{ApiError, Result};
use crate::state::App;

#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct NewUpload {
    pub name: String,
    pub size: u64,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct Upload {
    pub id: Uuid,
    pub received: u64,
}

/// A completed upload that a handler now owns. Deleted when dropped unless the
/// file was moved elsewhere first.
pub struct Uploaded {
    pub path: PathBuf,
    pub name: String,
}

impl Drop for Uploaded {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

async fn used_bytes(app: &App, user: Uuid) -> Result<u64> {
    let ids: Vec<(Uuid,)> =
        sqlx::query_as("SELECT id FROM projects WHERE owner_id = $1").bind(user).fetch_all(&app.db).await?;
    let pending: (i64,) = sqlx::query_as("SELECT COALESCE(SUM(size), 0)::bigint FROM uploads WHERE user_id = $1")
        .bind(user)
        .fetch_one(&app.db)
        .await?;
    let dirs: Vec<PathBuf> = ids.iter().map(|(id,)| app.projects_dir().join(id.to_string())).collect();
    let stored = crate::error::blocking(move || {
        fn size(dir: &std::path::Path) -> u64 {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| match e.metadata() {
                    Ok(m) if m.is_dir() => size(&e.path()),
                    Ok(m) => m.len(),
                    Err(_) => 0,
                })
                .sum()
        }
        Ok(dirs.iter().map(|d| size(d)).sum::<u64>())
    })
    .await?;
    Ok(stored + pending.0.max(0) as u64)
}

pub async fn create(State(app): State<App>, s: Session, Json(req): Json<NewUpload>) -> Result<Json<Upload>> {
    if req.size == 0 || req.size > app.config.max_upload_bytes {
        return Err(ApiError::TooLarge(format!("Files can be up to {} GB.", app.config.max_upload_bytes >> 30)));
    }
    // Abandoned uploads are removed after a day.
    let old: Vec<(Uuid,)> =
        sqlx::query_as("DELETE FROM uploads WHERE created_at < now() - interval '1 day' RETURNING id")
            .fetch_all(&app.db)
            .await?;
    for (id,) in old {
        let _ = tokio::fs::remove_file(app.uploads_dir().join(id.to_string())).await;
    }
    if used_bytes(&app, s.user_id).await? + req.size > app.config.max_user_bytes {
        return Err(ApiError::TooLarge("Your storage is full. Delete projects you no longer need.".into()));
    }
    let id = Uuid::new_v4();
    tokio::fs::File::create(app.uploads_dir().join(id.to_string())).await?;
    sqlx::query("INSERT INTO uploads (id, user_id, name, size) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(s.user_id)
        .bind(crate::files::safe_file_name(&req.name))
        .bind(req.size as i64)
        .execute(&app.db)
        .await?;
    Ok(Json(Upload { id, received: 0 }))
}

async fn row(app: &App, s: &Session, id: Uuid) -> Result<(String, i64, i64)> {
    sqlx::query_as("SELECT name, size, received FROM uploads WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(s.user_id)
        .fetch_optional(&app.db)
        .await?
        .ok_or(ApiError::NotFound)
}

pub async fn status(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<Json<Upload>> {
    let (_, _, received) = row(&app, &s, id).await?;
    Ok(Json(Upload { id, received: received as u64 }))
}

#[derive(Deserialize)]
pub struct Offset {
    offset: u64,
}

pub async fn chunk(
    State(app): State<App>,
    s: Session,
    Path(id): Path<Uuid>,
    Query(q): Query<Offset>,
    body: Body,
) -> Result<Json<Upload>> {
    let lock = app.project_lock(id);
    let _guard = lock.lock().await;
    let (_, size, received) = row(&app, &s, id).await?;
    if q.offset != received as u64 {
        return Err(ApiError::Conflict(format!("The upload continues at byte {received}.")));
    }
    let mut file = tokio::fs::OpenOptions::new().write(true).open(app.uploads_dir().join(id.to_string())).await?;
    // Drop bytes of an earlier, interrupted chunk.
    file.set_len(received as u64).await?;
    tokio::io::AsyncSeekExt::seek(&mut file, std::io::SeekFrom::End(0)).await?;
    let mut total = received as u64;
    let mut stream = body.into_data_stream();
    while let Some(part) = stream.next().await {
        let part = part.map_err(|_| ApiError::Invalid("The upload was interrupted.".into()))?;
        total += part.len() as u64;
        if total > size as u64 {
            return Err(ApiError::TooLarge("The file is larger than announced.".into()));
        }
        file.write_all(&part).await?;
    }
    file.flush().await?;
    sqlx::query("UPDATE uploads SET received = $2 WHERE id = $1").bind(id).bind(total as i64).execute(&app.db).await?;
    Ok(Json(Upload { id, received: total }))
}

/// Hand a finished upload to the caller.
pub async fn take(app: &App, s: &Session, id: Uuid) -> Result<Uploaded> {
    let (name, size, received) = row(app, s, id).await?;
    if size != received {
        return Err(ApiError::Conflict("The upload has not finished.".into()));
    }
    sqlx::query("DELETE FROM uploads WHERE id = $1").bind(id).execute(&app.db).await?;
    Ok(Uploaded { path: app.uploads_dir().join(id.to_string()), name })
}
