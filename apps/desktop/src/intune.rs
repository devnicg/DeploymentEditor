//! Intune client from the core plus Windows Credential Manager storage.

use anyhow::Result;

pub use de_core::intune::*;

const KEYRING_SERVICE: &str = "DeploymentEditor-Intune";

/// Client secret storage in the Windows Credential Manager (best effort).
pub fn stored_secret(tenant: &str, client_id: &str) -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, &format!("{}/{}", tenant.trim(), client_id.trim())).ok()?.get_password().ok()
}

pub fn store_secret(tenant: &str, client_id: &str, secret: Option<&str>) -> Result<()> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, &format!("{}/{}", tenant.trim(), client_id.trim()))?;
    match secret {
        Some(s) => entry.set_password(s)?,
        None => {
            let _ = entry.delete_credential();
        }
    }
    Ok(())
}
