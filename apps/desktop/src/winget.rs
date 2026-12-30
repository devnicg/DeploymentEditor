//! WinGet through the local `winget` CLI and PowerShell downloads (Windows).

use anyhow::{anyhow, bail, Result};
use std::path::Path;

use crate::system::{ps_quote, run_powershell_capture};
pub use de_core::winget::*;

/// `winget search <query>` (blocking, Windows only).
pub fn search(query: &str) -> Result<Vec<Hit>> {
    let script = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {{ Write-Output 'WINGET-NOT-FOUND'; exit 2 }}; \
         winget search --query {} --source winget --accept-source-agreements --disable-interactivity",
        ps_quote(query)
    );
    let (code, out) = run_powershell_capture(&script)?;
    if out.contains("WINGET-NOT-FOUND") {
        bail!("The winget command was not found. Install 'App Installer' from the Microsoft Store, or enter the package identifier and version manually.");
    }
    let hits = parse_search_output(&out);
    if hits.is_empty() && code != 0 && !out.contains("No package found") {
        bail!("winget search failed:\n{}", out.trim());
    }
    Ok(hits)
}

fn download_to(url: &str, dest: &Path) -> Result<()> {
    let script = format!(
        "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -UseBasicParsing -Uri {} -OutFile {}",
        ps_quote(url),
        ps_quote(&dest.to_string_lossy())
    );
    let (code, out) = run_powershell_capture(&script)?;
    if code != 0 || !dest.is_file() {
        bail!("Download failed: {url}\n{}", out.trim());
    }
    Ok(())
}

/// Download and parse the installer manifest (blocking, Windows only).
pub fn fetch_manifest(id: &str, version: &str) -> Result<Manifest> {
    let tmp = std::env::temp_dir().join(format!("de-winget-{}-{}.yaml", id, version));
    download_to(&manifest_url(id, version), &tmp)
        .map_err(|e| anyhow!("Could not load the manifest for {id} {version}. Check identifier and version.\n{e}"))?;
    let text = std::fs::read_to_string(&tmp)?;
    let _ = std::fs::remove_file(&tmp);
    let m = parse_installer_manifest(&text);
    if m.installers.is_empty() {
        bail!("The manifest of {id} {version} contains no installers.");
    }
    Ok(m)
}

/// Download an installer and require the file hash to match `InstallerSha256`.
pub fn download_installer(installer: &Installer, dest: &Path) -> Result<()> {
    if !is_sha256_hex(&installer.sha256) {
        bail!("The WinGet manifest does not include a valid InstallerSha256; refusing to download.");
    }
    download_to(&installer.url, dest)?;
    verify_installer_sha256(dest, &installer.sha256)
}
