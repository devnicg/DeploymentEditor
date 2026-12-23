//! Catalog, preview, checks, documentation, packaging, run kits, logs,
//! preferences.

use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use de_core::catalog::Catalog;
use de_core::generator;
use de_core::logs::{self, LogEntry};
use de_core::project::{DeploymentType, Project, DATABASE_FILE, DEPLOYMENT_FILE, SETUP_FILE};
use de_core::remote::RemoteOptions;
use de_core::report::{self, ReportOptions};
use de_core::validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::Session;
use crate::error::{blocking, ApiError, Result};
use crate::jobs::JobStatus;
use crate::projects::{access, open};
use crate::state::App;

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct ParameterView {
    pub name: String,
    pub ptype: String,
    pub description: String,
    pub required: bool,
    pub checkbox: bool,
    pub script: bool,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct CommandView {
    pub name: String,
    pub command: String,
    pub category: String,
    pub description: String,
    pub help_url: String,
    pub parameters: Vec<ParameterView>,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct Snippet {
    pub name: String,
    pub code: String,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct CatalogView {
    pub commands: Vec<CommandView>,
    pub snippets: Vec<Snippet>,
    pub syntax_check: bool,
}

pub async fn catalog(State(app): State<App>, _: Session) -> Result<Json<CatalogView>> {
    let paths = app.paths.clone();
    let snippets = blocking(move || {
        Ok(de_core::plugins::load_snippets(&paths.snippets())
            .into_iter()
            .filter_map(|s| {
                let code = de_core::plugins::read_text_file(&s.path).ok()?;
                Some(Snippet { name: s.file_name.trim_end_matches(".ps1").replace('_', " "), code })
            })
            .collect())
    })
    .await?;
    let commands = app
        .catalog
        .visible_commands()
        .map(|c| CommandView {
            name: c.name.clone(),
            command: c.command.clone(),
            category: c.category.clone(),
            description: c.description.clone(),
            help_url: Catalog::help_url(&c.command),
            parameters: app
                .catalog
                .parameters(&c.command)
                .iter()
                .map(|p| ParameterView {
                    name: p.name.clone(),
                    ptype: p.ptype.clone(),
                    description: p.description.clone(),
                    required: p.required,
                    checkbox: p.is_checkbox(),
                    script: p.control.eq_ignore_ascii_case("Script"),
                })
                .collect(),
        })
        .collect();
    Ok(Json(CatalogView { commands, snippets, syntax_check: app.config.pwsh_socket.is_some() }))
}

/// Write `Invoke-AppDeployToolkit.ps1` from the current sequence.
pub fn generate(app: &App, p: &Project) -> Result<()> {
    generator::generate_deployment_file(p, &app.catalog, &app.paths.template_script())?;
    Ok(())
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct Script {
    pub script: String,
}

/// Generate and return the deployment script.
pub async fn script(State(app): State<App>, s: Session, UrlPath(id): UrlPath<Uuid>) -> Result<Json<Script>> {
    let project = access(&app, &s, id).await?;
    let (folder, worker) = (project.folder.clone(), app.clone());
    let script = blocking(move || {
        let p = open(&folder)?;
        generate(&worker, &p)?;
        Ok(std::fs::read_to_string(p.deployment_file())?.trim_start_matches('\u{feff}').to_string())
    })
    .await?;
    sqlx::query("UPDATE projects SET last_generated = now() WHERE id = $1").bind(id).execute(&app.db).await?;
    Ok(Json(Script { script }))
}

#[derive(Deserialize, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct SyntaxError {
    /// Step ID, or 0 for the generated deployment script.
    pub id: i64,
    pub line: u32,
    pub message: String,
}

/// The parser has no network; it listens on a socket in a shared volume.
/// One request per connection: write, close our side, read the answer.
#[cfg(unix)]
async fn ask_parser(socket: &std::path::Path, request: &[u8]) -> std::io::Result<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::UnixStream::connect(socket).await?;
    stream.write_all(request).await?;
    stream.shutdown().await?;
    let mut answer = Vec::new();
    stream.take(4 << 20).read_to_end(&mut answer).await?;
    Ok(answer)
}

#[cfg(not(unix))]
async fn ask_parser(_: &std::path::Path, _: &[u8]) -> std::io::Result<Vec<u8>> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Parse the script and every custom script with PowerShell (parse only).
pub async fn syntax(State(app): State<App>, s: Session, UrlPath(id): UrlPath<Uuid>) -> Result<Json<Vec<SyntaxError>>> {
    let socket = app
        .config
        .pwsh_socket
        .clone()
        .ok_or_else(|| ApiError::Unavailable("The syntax check is not configured.".into()))?;
    let project = access(&app, &s, id).await?;
    let (folder, worker) = (project.folder.clone(), app.clone());
    let items = blocking(move || {
        let p = open(&folder)?;
        generate(&worker, &p)?;
        let mut items =
            vec![(0i64, std::fs::read_to_string(p.deployment_file())?.trim_start_matches('\u{feff}').to_string())];
        for dt in DeploymentType::ALL {
            for a in p.actions(dt)? {
                if a.is_custom_script() && !a.disabled {
                    items.push((a.id, a.value("Script").to_string()));
                }
            }
        }
        Ok(items.into_iter().map(|(id, code)| serde_json::json!({ "id": id, "code": code })).collect::<Vec<_>>())
    })
    .await?;
    let request = serde_json::to_vec(&items).map_err(anyhow::Error::from)?;
    let body = tokio::time::timeout(std::time::Duration::from_secs(30), ask_parser(&socket, &request))
        .await
        .map_err(std::io::Error::from)
        .and_then(|r| r)
        .map_err(|e| {
            tracing::warn!(error = %e, "syntax check service failed");
            ApiError::Unavailable("The syntax check is not responding.".into())
        })?;
    let errors = de_core::ps::parse_syntax_output(&body)?;
    Ok(Json(errors.into_iter().map(|(id, line, message)| SyntaxError { id, line, message }).collect()))
}

#[derive(Deserialize)]
pub struct ReportQuery {
    #[serde(default)]
    include_disabled: bool,
    #[serde(default)]
    include_code: bool,
    #[serde(default)]
    include_checks: bool,
}

pub async fn pdf(
    State(app): State<App>,
    s: Session,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<ReportQuery>,
) -> Result<Response> {
    let project = access(&app, &s, id).await?;
    let (folder, catalog) = (project.folder.clone(), app.catalog.clone());
    let (name, bytes) = blocking(move || {
        let p = open(&folder)?;
        let issues = validate::validate(&p, &catalog);
        let opts = ReportOptions {
            include_disabled: q.include_disabled,
            include_code: q.include_code,
            include_checks: q.include_checks,
        };
        let name = crate::files::safe_file_name(&format!("{} - Documentation", p.display_name()));
        Ok((name, report::build(&p, &catalog, &issues, opts)?))
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}.pdf\"")),
        ],
        bytes,
    )
        .into_response())
}

/// Build `Invoke-AppDeployToolkit.intunewin` as a job.
pub async fn intunewin(State(app): State<App>, s: Session, UrlPath(id): UrlPath<Uuid>) -> Result<Json<JobStatus>> {
    let project = access(&app, &s, id).await?;
    let worker = app.clone();
    let status = app.jobs.start(&app, s.user_id, id, "Creating the Intune package", move |job| {
        // Holding the project lock keeps the files stable while they are read.
        let folder = project.folder.clone();
        let p = open(&folder).map_err(anyhow::Error::from)?;
        generate(&worker, &p).map_err(anyhow::Error::from)?;
        let out = worker.work_dir().join(job.id().to_string());
        std::fs::create_dir_all(&out)?;
        let path =
            de_core::intunewin::create_package_file(&folder, SETUP_FILE, &out, &mut |f, text| job.progress(f, text))?;
        job.file(path);
        Ok("Intune package created".into())
    });
    Ok(Json(status))
}

#[derive(Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[ts(export)]
pub enum RunKit {
    /// Run on this computer.
    Local { deployment: DeploymentType, deploy_mode: String },
    /// Test in Windows Sandbox.
    Sandbox,
    /// Deploy to other computers over WinRM or a scheduled task.
    Remote { deployment: DeploymentType, options: RemoteOptions },
}

const README: &str = "Extract this whole folder, then double-click the .cmd file.\r\n";

fn cmd_for(script: &str) -> String {
    format!("@echo off\r\npowershell.exe -NoProfile -ExecutionPolicy Bypass -File \"%~dp0{script}\"\r\npause\r\n")
}

fn write_ps(path: &Path, content: &str) -> std::io::Result<()> {
    std::fs::write(path, format!("\u{feff}{}", de_core::plugins::to_crlf(content)))
}

/// Copy the project without the editor's own files.
fn copy_package(project: &Path, to: &Path) -> std::io::Result<()> {
    de_core::project::copy_dir_all(project, to)?;
    let _ = std::fs::remove_file(to.join(DATABASE_FILE));
    let _ = std::fs::remove_file(to.join(format!("{DEPLOYMENT_FILE}.template")));
    Ok(())
}

fn build_kit(app: &App, folder: &Path, stage: &Path, kit: RunKit) -> Result<String> {
    let p = open(folder)?;
    generate(app, &p)?;
    let name = p.display_name();
    std::fs::create_dir_all(stage)?;
    std::fs::write(stage.join("README.txt"), README)?;
    let label = match kit {
        RunKit::Local { deployment, deploy_mode } => {
            if !de_core::condition::DEPLOY_MODES.contains(&deploy_mode.as_str()) {
                return Err(ApiError::Invalid("Unknown deploy mode.".into()));
            }
            copy_package(folder, &stage.join("Package"))?;
            let cmd = format!(
                "@echo off\r\n\"%~dp0Package\\{SETUP_FILE}\" -DeploymentType {} -DeployMode {deploy_mode}\r\necho Exit code %errorlevel%\r\npause\r\n",
                deployment.as_psadt()
            );
            std::fs::write(stage.join(format!("{}.cmd", deployment.as_psadt())), cmd)?;
            deployment.as_psadt().to_string()
        }
        RunKit::Sandbox => {
            copy_package(folder, &stage.join("Package"))?;
            let template = std::fs::read_to_string(app.paths.sandbox_template())?;
            let start = format!(
                "$ErrorActionPreference = 'Stop'\n\
                 $folder = [Security.SecurityElement]::Escape((Join-Path $PSScriptRoot 'Package') + '\\')\n\
                 $wsb = @'\n{}\n'@\n\
                 $file = Join-Path $PSScriptRoot 'DeploymentEditor.wsb'\n\
                 Set-Content -LiteralPath $file -Value $wsb.Replace('$(ProjectPath)', $folder) -Encoding UTF8\n\
                 Invoke-Item -LiteralPath $file\n",
                template.trim_start_matches('\u{feff}').trim_end()
            );
            write_ps(&stage.join("Start-Sandbox.ps1"), &start)?;
            std::fs::write(stage.join("Sandbox.cmd"), cmd_for("Start-Sandbox.ps1"))?;
            "Sandbox".into()
        }
        RunKit::Remote { deployment, mut options } => {
            options.deployment = Some(deployment);
            de_core::remote::prepare_portable(folder, &name, &options, stage).map_err(ApiError::invalid)?;
            std::fs::write(stage.join("Run-Remote.cmd"), cmd_for("Run-Remote.ps1"))?;
            "Remote".into()
        }
    };
    Ok(crate::files::safe_file_name(&format!("{name} - {label}")))
}

pub async fn runkit(
    State(app): State<App>,
    s: Session,
    UrlPath(id): UrlPath<Uuid>,
    Json(kit): Json<RunKit>,
) -> Result<Response> {
    let project = access(&app, &s, id).await?;
    let work = app.work_dir().join(Uuid::new_v4().to_string());
    let _permit = app.heavy.clone().acquire_owned().await.map_err(anyhow::Error::from)?;
    let (folder, worker, dir) = (project.folder.clone(), app.clone(), work.clone());
    let zip = blocking(move || {
        let stage = dir.join("kit");
        let name = build_kit(&worker, &folder, &stage, kit)?;
        let zip: PathBuf = dir.join(format!("{name}.zip"));
        de_core::intunewin::zip_project(&stage, &zip)?;
        Ok(zip)
    })
    .await;
    let response = match zip {
        Ok(zip) => crate::files::attachment(&zip).await,
        Err(e) => Err(e),
    };
    let _ = tokio::fs::remove_dir_all(&work).await;
    response
}

/// Add the bundled corporate assets ("Company Branding" plugin).
pub async fn branding(State(app): State<App>, s: Session, UrlPath(id): UrlPath<Uuid>) -> Result<()> {
    let project = access(&app, &s, id).await?;
    let from = app.paths.plugins().join("Enabled-CompanyBranding").join("Assets");
    let to = project.folder.join("Assets");
    blocking(move || Ok(de_core::project::copy_dir_all(&from, &to)?)).await
}

/// Helper scripts the desktop app used to launch; here they are downloads.
pub async fn helper_script(State(app): State<App>, _: Session, UrlPath(name): UrlPath<String>) -> Result<Response> {
    let path = match name.as_str() {
        "help-console" => app.paths.scripts().join("PSADT4-HelpConsole.ps1"),
        "install-module" => {
            app.paths.plugins().join("Enabled-Install_PSAppDeployToolkit/Install-PSAppDeployToolkit.ps1")
        }
        _ => return Err(ApiError::NotFound),
    };
    crate::files::attachment(&path).await
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct OpenLogs {
    pub uploads: Vec<Uuid>,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct LogView {
    pub files: Vec<String>,
    pub entries: Vec<LogEntry>,
}

const MAX_LOG: u64 = 30 * 1024 * 1024;

/// Parse uploaded PSADT / CMTrace logs. Nothing is kept.
pub async fn read_logs(State(app): State<App>, s: Session, Json(req): Json<OpenLogs>) -> Result<Json<LogView>> {
    if req.uploads.len() > 20 {
        return Err(ApiError::Invalid("Open up to 20 log files at once.".into()));
    }
    let mut files = Vec::new();
    for id in req.uploads {
        files.push(crate::uploads::take(&app, &s, id).await?);
    }
    blocking(move || {
        let mut view = LogView { files: Vec::new(), entries: Vec::new() };
        let mut total = 0;
        for f in &files {
            total += std::fs::metadata(&f.path)?.len();
            if total > MAX_LOG {
                return Err(ApiError::TooLarge("Log files can be up to 30 MB together.".into()));
            }
            let text = logs::read_log_file(&f.path)?;
            view.entries.extend(logs::parse_log(&text, view.files.len()));
            view.files.push(f.name.clone());
        }
        Ok(Json(view))
    })
    .await
}

pub async fn get_prefs(State(app): State<App>, s: Session) -> Result<Json<serde_json::Value>> {
    let (prefs,): (serde_json::Value,) =
        sqlx::query_as("SELECT prefs FROM users WHERE id = $1").bind(s.user_id).fetch_one(&app.db).await?;
    Ok(Json(prefs))
}

pub async fn put_prefs(State(app): State<App>, s: Session, Json(prefs): Json<serde_json::Value>) -> Result<()> {
    if !prefs.is_object() || prefs.to_string().len() > 16 * 1024 {
        return Err(ApiError::Invalid("Preferences must be a small object.".into()));
    }
    sqlx::query("UPDATE users SET prefs = $2 WHERE id = $1").bind(s.user_id).bind(prefs).execute(&app.db).await?;
    Ok(())
}
