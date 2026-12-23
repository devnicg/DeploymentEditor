//! Files inside a project folder. Paths are always relative and may not leave
//! the folder.

use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::Session;
use crate::error::{blocking, ApiError, Result};
use crate::projects::access;
use crate::state::App;

const MAX_TEXT: u64 = 2 * 1024 * 1024;

/// Join a user-supplied relative path onto `root`, refusing anything that could
/// escape it (absolute paths, `..`, drive letters, symbolic links).
pub fn resolve(root: &Path, relative: &str) -> Result<PathBuf> {
    let bad = || ApiError::Invalid("That is not a valid file name.".into());
    let relative = relative.replace('\\', "/");
    if relative.len() > 400 || relative.contains(['\0', ':']) {
        return Err(bad());
    }
    let mut out = root.to_path_buf();
    for part in Path::new(&relative).components() {
        match part {
            Component::Normal(p) => out.push(p),
            _ => return Err(bad()),
        }
        if out.is_symlink() {
            return Err(bad());
        }
    }
    Ok(out)
}

/// A name that is safe as a single path segment and in a header.
pub fn safe_file_name(name: &str) -> String {
    let n: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || " ._-()".contains(c) { c } else { '_' })
        .take(120)
        .collect();
    let n = n.trim_matches([' ', '.']).to_string();
    if n.is_empty() {
        "download".into()
    } else {
        n
    }
}

/// Stream a file as a download the browser never renders.
pub async fn attachment(path: &Path) -> Result<Response> {
    let file = tokio::fs::File::open(path).await.map_err(|_| ApiError::NotFound)?;
    let size = file.metadata().await?.len();
    let name = safe_file_name(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::CONTENT_LENGTH, size.to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
        ],
        Body::from_stream(tokio_util::io::ReaderStream::new(file)),
    )
        .into_response())
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct FileEntry {
    /// Relative to the project folder, with `/` separators.
    pub path: String,
    pub dir: bool,
    pub size: u64,
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<FileEntry>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_symlink() || out.len() >= 5000 {
            continue;
        }
        let path = entry.path();
        let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        out.push(FileEntry { path: relative, dir: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() } });
        if meta.is_dir() {
            walk(root, &path, out)?;
        }
    }
    Ok(())
}

pub async fn list(State(app): State<App>, s: Session, UrlPath(id): UrlPath<Uuid>) -> Result<Json<Vec<FileEntry>>> {
    let project = access(&app, &s, id).await?;
    let folder = project.folder.clone();
    let mut entries = blocking(move || {
        let mut out = Vec::new();
        walk(&folder, &folder, &mut out)?;
        Ok(out)
    })
    .await?;
    entries.sort_by_key(|e| e.path.to_lowercase());
    Ok(Json(entries))
}

#[derive(Deserialize)]
pub struct At {
    path: String,
}

/// The project database is only changed through editor operations.
fn writable(folder: &Path, relative: &str) -> Result<PathBuf> {
    let path = resolve(folder, relative)?;
    if path == folder || path == folder.join(de_core::project::DATABASE_FILE) {
        return Err(ApiError::Invalid("That file is managed by the editor.".into()));
    }
    Ok(path)
}

pub async fn download(
    State(app): State<App>,
    s: Session,
    UrlPath(id): UrlPath<Uuid>,
    Query(at): Query<At>,
) -> Result<Response> {
    let project = access(&app, &s, id).await?;
    attachment(&resolve(&project.folder, &at.path)?).await
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct TextFile {
    pub content: String,
}

pub async fn read_text(
    State(app): State<App>,
    s: Session,
    UrlPath(id): UrlPath<Uuid>,
    Query(at): Query<At>,
) -> Result<Json<TextFile>> {
    let project = access(&app, &s, id).await?;
    let path = resolve(&project.folder, &at.path)?;
    let meta = tokio::fs::metadata(&path).await.map_err(|_| ApiError::NotFound)?;
    if !meta.is_file() || meta.len() > MAX_TEXT {
        return Err(ApiError::Invalid("Only text files up to 2 MB can be opened.".into()));
    }
    let bytes = tokio::fs::read(&path).await?;
    Ok(Json(TextFile { content: de_core::plugins::decode_text(&bytes) }))
}

pub async fn write_text(
    State(app): State<App>,
    s: Session,
    UrlPath(id): UrlPath<Uuid>,
    Query(at): Query<At>,
    Json(file): Json<TextFile>,
) -> Result<()> {
    let project = access(&app, &s, id).await?;
    let path = writable(&project.folder, &at.path)?;
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    // Windows PowerShell 5.1 needs the BOM to read UTF-8.
    let mut bytes = if at.path.to_ascii_lowercase().contains(".ps") { vec![0xEF, 0xBB, 0xBF] } else { Vec::new() };
    bytes.extend_from_slice(de_core::plugins::to_crlf(&file.content).as_bytes());
    tokio::fs::write(path, bytes).await?;
    Ok(())
}

pub async fn delete(
    State(app): State<App>,
    s: Session,
    UrlPath(id): UrlPath<Uuid>,
    Query(at): Query<At>,
) -> Result<()> {
    let project = access(&app, &s, id).await?;
    let path = writable(&project.folder, &at.path)?;
    let meta = tokio::fs::symlink_metadata(&path).await.map_err(|_| ApiError::NotFound)?;
    if meta.is_dir() {
        tokio::fs::remove_dir_all(path).await?;
    } else {
        tokio::fs::remove_file(path).await?;
    }
    Ok(())
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct Place {
    /// Destination relative to the project folder.
    pub path: String,
    /// A finished upload, or `null` to create a folder.
    pub upload: Option<Uuid>,
}

pub async fn place(
    State(app): State<App>,
    s: Session,
    UrlPath(id): UrlPath<Uuid>,
    Json(req): Json<Place>,
) -> Result<()> {
    let project = access(&app, &s, id).await?;
    let path = writable(&project.folder, &req.path)?;
    let Some(upload) = req.upload else {
        tokio::fs::create_dir_all(path).await?;
        return Ok(());
    };
    let file = crate::uploads::take(&app, &s, upload).await?;
    if path.is_dir() {
        return Err(ApiError::Conflict("A folder with that name exists.".into()));
    }
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::rename(&file.path, &path).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_cannot_escape() {
        let root = Path::new("/data/p");
        assert_eq!(resolve(root, "Files\\a.msi").unwrap(), root.join("Files/a.msi"));
        for bad in ["../x", "Files/../../x", "/etc/passwd", "C:\\x", "\\\\server\\share", "a\0b"] {
            assert!(resolve(root, bad).is_err(), "{bad}");
        }
        assert_eq!(safe_file_name("a\"\r\n/b.zip"), "a____b.zip");
    }
}
