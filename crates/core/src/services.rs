//! Workflows that used to live in the desktop application state: creating a
//! project from an installer, naming new steps and normalising edits.

use std::path::Path;

use anyhow::{bail, Result};

use crate::catalog::Catalog;
use crate::detection;
use crate::paths::AppPaths;
use crate::plugins::to_crlf;
use crate::project::{keys, Action, DeploymentType, Project};
use crate::winget::Manifest;

/// MSI properties read from an installer.
#[derive(Clone, Debug, Default)]
pub struct MsiProperties {
    pub manufacturer: String,
    pub product_name: String,
    pub product_code: String,
    pub product_version: String,
}

pub enum Source<'a> {
    Blank,
    /// The installer is already stored in `Files\<file>`.
    Exe {
        file: &'a str,
    },
    Msi {
        file: &'a str,
        info: &'a MsiProperties,
    },
}

/// "Set-ADTRegistryKey" -> "Set Registry Key"
pub fn new_action_name(command: &str) -> String {
    let (verb, noun) = command.split_once('-').unwrap_or((command, ""));
    let noun = noun.strip_prefix("ADT").unwrap_or(noun);
    let mut words = String::new();
    let chars: Vec<char> = noun.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        let boundary = i > 0
            && c.is_uppercase()
            && (chars[i - 1].is_lowercase() || chars.get(i + 1).map(|n| n.is_lowercase()).unwrap_or(false));
        if boundary {
            words.push(' ');
        }
        words.push(*c);
    }
    format!("{verb} {words}").trim().to_string()
}

/// Create a project in `folder` with the steps an import of `source` produces.
/// Installer files must be copied to `Files\` by the caller afterwards or before;
/// copying the framework never removes existing files.
pub fn create_project(paths: &AppPaths, folder: &Path, name: &str, source: Source) -> Result<Project> {
    let mut project = Project::create(paths, folder)?;
    let name = if name.trim().is_empty() { "New Project" } else { name.trim() };
    project.set_setting(keys::PROJECT_NAME, name)?;
    project.set_setting(keys::APP_ARCH, "x64")?;
    project.set_setting(keys::APP_LANGUAGE, "EN")?;
    match source {
        Source::Blank => {
            project.set_setting(keys::APP_VERSION, "1.0")?;
            project.set_setting(keys::APP_AUTHOR, "Deployment Editor")?;
        }
        Source::Exe { file } => {
            project.set_setting(keys::APP_VERSION, "1.0")?;
            project.set_setting(keys::APP_VENDOR, "Your vendor")?;
            project.set_setting(keys::APP_NAME, "App name")?;
            project.set_setting(keys::APP_AUTHOR, "Executable Import by Deployment Editor")?;
            project.add_action(
                DeploymentType::Installation,
                "Start-ADTProcess",
                "Start Installer",
                "Start the installer",
                &[("FilePath", file)],
            )?;
        }
        Source::Msi { file, info } => {
            project.set_setting(keys::APP_VERSION, &info.product_version)?;
            project.set_setting(keys::APP_VENDOR, &info.manufacturer)?;
            project.set_setting(keys::APP_NAME, &info.product_name)?;
            project.set_setting(keys::APP_AUTHOR, "MSI Import by Deployment Editor")?;
            project.add_action(
                DeploymentType::Installation,
                "Start-ADTMsiProcess",
                "Run MSI installer",
                "Start the installer",
                &[("FilePath", file), ("Action", "Install")],
            )?;
            if detection::is_guid(&info.product_code) {
                let code = detection::normalize_guid(&info.product_code);
                project.set_setting(detection::PRODUCT_CODE_KEY, &code)?;
                project.add_action(
                    DeploymentType::Uninstall,
                    "Start-ADTMsiProcess",
                    "Run MSI uninstall",
                    "Start the uninstall",
                    &[("ProductCode", &code), ("Action", "Uninstall")],
                )?;
            } else {
                project.add_action(
                    DeploymentType::Uninstall,
                    "Start-ADTMsiProcess",
                    "Run MSI uninstall",
                    "Start the uninstall",
                    &[("FilePath", file), ("Action", "Uninstall")],
                )?;
            }
        }
    }
    Ok(project)
}

/// File name used for a WinGet installer inside `Files\`.
pub fn winget_file_name(manifest: &Manifest, installer: usize) -> Result<String> {
    let Some(ins) = manifest.installers.get(installer) else { bail!("No installer selected.") };
    let Some(ext) = ins.local_extension() else {
        bail!(
            "The installer type '{}' is not supported for automated sequence generation (only EXE and MSI).",
            ins.installer_type
        );
    };
    Ok(format!("Installer.{ext}"))
}

/// Create a project for a WinGet package (the caller downloads the installer).
pub fn create_winget_project(
    paths: &AppPaths,
    folder: &Path,
    manifest: &Manifest,
    installer: usize,
) -> Result<Project> {
    let file = winget_file_name(manifest, installer)?;
    let Some(ins) = manifest.installers.get(installer) else { bail!("No installer selected.") };
    let mut project = Project::create(paths, folder)?;
    let (vendor, name) = manifest.vendor_and_name();
    project.set_setting(keys::PROJECT_NAME, &format!("{name} {}", manifest.version))?;
    project.set_setting(keys::APP_NAME, &name)?;
    project.set_setting(keys::APP_VERSION, &manifest.version)?;
    project.set_setting(keys::APP_VENDOR, &vendor)?;
    project.set_setting(keys::APP_ARCH, &ins.architecture)?;
    project.set_setting(keys::APP_LANGUAGE, "EN")?;
    project.set_setting(keys::APP_AUTHOR, "WinGet Import by Deployment Editor")?;

    if file.ends_with(".msi") {
        project.add_action(
            DeploymentType::Installation,
            "Start-ADTMsiProcess",
            "Start MSI Installer",
            "Running the setup installer",
            &[("FilePath", &file), ("Action", "Install")],
        )?;
        if detection::is_guid(ins.product_code.trim()) {
            let code = detection::normalize_guid(ins.product_code.trim());
            project.set_setting(detection::PRODUCT_CODE_KEY, &code)?;
            project.add_action(
                DeploymentType::Uninstall,
                "Start-ADTMsiProcess",
                "Run MSI uninstall",
                "Uninstall by product code",
                &[("ProductCode", &code), ("Action", "Uninstall")],
            )?;
        }
    } else {
        project.add_action(
            DeploymentType::Installation,
            "Start-ADTProcess",
            "Start EXE Installer",
            "Running the setup installer",
            &[("FilePath", &file), ("ArgumentList", &ins.silent_switch())],
        )?;
    }
    Ok(project)
}

/// The step a dropped file turns into. `relative` is the value written to the
/// step, `content` the text of a `.ps1` file.
pub fn action_for_file(relative: &str, content: Option<&str>) -> (String, String, Vec<(String, String)>) {
    let file_name = relative.rsplit(['/', '\\']).next().unwrap_or(relative).to_string();
    let ext = file_name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let pair = |k: &str, v: &str| (k.to_string(), v.to_string());
    match ext.as_str() {
        "lnk" => ("Remove-ADTFile".into(), format!("Remove Shortcut ({relative})"), vec![pair("Path", relative)]),
        "msi" => (
            "Start-ADTMsiProcess".into(),
            format!("Install {file_name}"),
            vec![pair("FilePath", relative), pair("Action", "Install")],
        ),
        "ps1" => (
            crate::catalog::CUSTOM_SCRIPT.into(),
            format!("PowerShell script ({file_name})"),
            vec![pair("Script", &to_crlf(content.unwrap_or_default()))],
        ),
        _ => ("Start-ADTProcess".into(), format!("Run {file_name}"), vec![pair("FilePath", relative)]),
    }
}

/// Make sure every catalog parameter has a row (same as the original Save).
pub fn prepare_for_save(a: &mut Action, catalog: &Catalog) {
    if a.is_custom_script() {
        let script = to_crlf(a.value("Script"));
        a.set_value("Script", script);
        return;
    }
    for p in catalog.parameters(&a.command) {
        if !a.values.iter().any(|(n, _)| n == &p.name) {
            let v = if p.is_checkbox() { "0" } else { "" };
            a.values.push((p.name.clone(), v.into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_names() {
        assert_eq!(new_action_name("Set-ADTRegistryKey"), "Set Registry Key");
        assert_eq!(new_action_name("ConvertTo-ADTNTAccountOrSID"), "ConvertTo NT Account Or SID");
    }

    #[test]
    fn files_become_steps() {
        let (cmd, name, values) = action_for_file("setup.msi", None);
        assert_eq!(cmd, "Start-ADTMsiProcess");
        assert_eq!(name, "Install setup.msi");
        assert_eq!(values.len(), 2);
        assert_eq!(action_for_file("a.lnk", None).0, "Remove-ADTFile");
        assert_eq!(action_for_file("x.ps1", Some("a\nb")).2[0].1, "a\r\nb");
    }
}
