//! Create projects from installers and from exported projects. File types are
//! decided by content, not by name.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use anyhow::anyhow;
use de_core::paths::AppPaths;
use de_core::project::{Project, DATABASE_FILE};
use de_core::services::{self, MsiProperties, Source};

use crate::error::{ApiError, Result};
use crate::uploads::Uploaded;

const MAX_UNPACKED: u64 = 20 << 30;
const MAX_ENTRIES: usize = 20_000;

fn magic(path: &Path) -> std::io::Result<[u8; 8]> {
    let mut head = [0u8; 8];
    let mut file = File::open(path)?;
    let n = file.read(&mut head)?;
    head[n..].fill(0);
    Ok(head)
}

const OLE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

pub fn msi_properties(path: &Path) -> anyhow::Result<MsiProperties> {
    let mut package = msi::open(path).map_err(|e| anyhow!("The MSI file can't be read: {e}"))?;
    let rows = package
        .select_rows(msi::Select::table("Property"))
        .map_err(|e| anyhow!("The MSI file has no readable properties: {e}"))?;
    let mut info = MsiProperties::default();
    for row in rows {
        let (Some(key), Some(value)) = (row[0].as_str(), row[1].as_str()) else { continue };
        let slot = match key {
            "Manufacturer" => &mut info.manufacturer,
            "ProductName" => &mut info.product_name,
            "ProductCode" => &mut info.product_code,
            "ProductVersion" => &mut info.product_version,
            _ => continue,
        };
        *slot = value.chars().take(255).collect();
    }
    Ok(info)
}

pub fn from_installer(paths: &AppPaths, folder: &Path, name: &str, upload: Uploaded) -> Result<()> {
    let head = magic(&upload.path)?;
    let lower = upload.name.to_ascii_lowercase();
    let msi = if head == OLE && lower.ends_with(".msi") {
        Some(msi_properties(&upload.path).map_err(ApiError::invalid)?)
    } else if head.starts_with(b"MZ") && lower.ends_with(".exe") {
        None
    } else {
        return Err(ApiError::Invalid("Choose a Windows installer (.exe or .msi).".into()));
    };
    let source = match &msi {
        Some(info) => Source::Msi { file: &upload.name, info },
        None => Source::Exe { file: &upload.name },
    };
    let project = services::create_project(paths, folder, name, source)?;
    let files = project.files_folder();
    std::fs::create_dir_all(&files)?;
    std::fs::rename(&upload.path, files.join(&upload.name))?;
    Ok(())
}

pub fn from_project_file(paths: &AppPaths, folder: &Path, upload: Uploaded) -> Result<()> {
    let head = magic(&upload.path)?;
    if head.starts_with(b"SQLite f") {
        // A database on its own gets a fresh framework around it.
        Project::create(paths, folder)?;
        return de_core::import::import_database(&upload.path, &folder.join(DATABASE_FILE)).map_err(ApiError::invalid);
    }
    if !head.starts_with(b"PK") {
        return Err(ApiError::Invalid("Choose an exported project (.zip) or a project database (.db).".into()));
    }
    unpack(paths, folder, File::open(&upload.path)?)
}

fn unpack(paths: &AppPaths, folder: &Path, zip: impl Read + Seek) -> Result<()> {
    let mut archive = zip::ZipArchive::new(zip).map_err(ApiError::invalid)?;
    if archive.len() > MAX_ENTRIES {
        return Err(ApiError::TooLarge("The archive has too many files.".into()));
    }
    // The project may sit inside one top-level folder.
    let prefix = archive
        .file_names()
        .filter_map(std::result::Result::ok)
        .find_map(|n| {
            let n = n.replace('\\', "/");
            n.strip_suffix(DATABASE_FILE).filter(|p| p.is_empty() || p.matches('/').count() == 1).map(str::to_string)
        })
        .ok_or_else(|| ApiError::Invalid(format!("The archive has no {DATABASE_FILE}.")))?;
    Project::create(paths, folder)?;
    let database = folder.join("upload.db.part");
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(ApiError::invalid)?;
        let name = entry.name().map_err(ApiError::invalid)?.replace('\\', "/");
        let Some(relative) = name.strip_prefix(&prefix) else { continue };
        if relative.is_empty() || entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let target =
            if relative == DATABASE_FILE { database.clone() } else { crate::files::resolve(folder, relative)? };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Count what actually comes out; archive headers can lie.
        let written = std::io::copy(&mut (&mut entry).take(MAX_UNPACKED - total + 1), &mut File::create(&target)?)?;
        total += written;
        if total > MAX_UNPACKED {
            return Err(ApiError::TooLarge("The unpacked project is too large.".into()));
        }
    }
    de_core::import::import_database(&database, &folder.join(DATABASE_FILE)).map_err(ApiError::invalid)?;
    std::fs::remove_file(database)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn archive_entries_cannot_leave_the_project() {
        let dir = std::env::temp_dir().join(format!("de-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = AppPaths::detect();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file(DATABASE_FILE, opts).unwrap();
        zip.start_file("../escaped.txt", opts).unwrap();
        zip.write_all(b"x").unwrap();
        let data = zip.finish().unwrap();
        assert!(unpack(&paths, &dir.join("p"), data).is_err());
        assert!(!dir.join("escaped.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
