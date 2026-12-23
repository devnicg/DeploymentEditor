//! Microsoft Intune: sign in (device code or client secret), search apps and
//! upload the package. Tokens stay in memory; a remembered client secret is
//! stored encrypted.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::anyhow;
use axum::extract::{Path, Query, State};
use axum::Json;
use de_core::detection::DetectionRule;
use de_core::intune::{self, Auth, Endpoints, ExistingApp, Graph, IntuneAppSettings, Token, APP_ID_KEY, SETTINGS_KEY};
use de_core::project::SETUP_FILE;
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::Session;
use crate::crypto;
use crate::error::{blocking, ApiError, Result};
use crate::jobs::{DeviceCode, JobStatus};
use crate::projects::{access, open};
use crate::state::App;

/// One Intune sign-in per user.
#[derive(Clone, Default)]
pub struct Connections(Arc<Mutex<HashMap<Uuid, (Auth, Token)>>>);

impl Connections {
    fn graph(&self, user: Uuid) -> Result<Graph> {
        let map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (auth, token) = map
            .get(&user)
            .filter(|(_, t)| t.valid_for(Duration::from_secs(600)))
            .ok_or_else(|| ApiError::Conflict("Sign in to Microsoft Intune first.".into()))?;
        Ok(Graph::new(Endpoints::default(), auth.clone(), token.clone()))
    }
    fn set(&self, user: Uuid, auth: Auth, token: Token) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(user, (auth, token));
    }
    pub fn forget(&self, user: Uuid) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&user);
    }
}

/// Tenant and client IDs become part of a URL.
fn check_id(value: &str, what: &str) -> Result<String> {
    let v = value.trim();
    if v.len() > 128 || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
        return Err(ApiError::Invalid(format!("The {what} is not valid.")));
    }
    Ok(v.to_string())
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct Connect {
    pub tenant: String,
    pub client_id: String,
    pub use_secret: bool,
    /// Empty to use the stored secret.
    pub secret: String,
    pub remember: bool,
}

async fn stored_secret(app: &App, user: Uuid, name: &str) -> Result<Option<String>> {
    let row: Option<(Vec<u8>, Vec<u8>)> =
        sqlx::query_as("SELECT nonce, data FROM secrets WHERE user_id = $1 AND name = $2")
            .bind(user)
            .bind(name)
            .fetch_optional(&app.db)
            .await?;
    let Some((nonce, data)) = row else { return Ok(None) };
    let plain = crypto::decrypt(&app.config.secret_key, &nonce, &data)?;
    Ok(Some(String::from_utf8(plain).map_err(anyhow::Error::from)?))
}

pub async fn connect(State(app): State<App>, s: Session, Json(req): Json<Connect>) -> Result<Json<JobStatus>> {
    let tenant = check_id(&req.tenant, "tenant ID")?;
    let client_id = check_id(&req.client_id, "client ID")?;
    let secret = if !req.use_secret {
        String::new()
    } else {
        if tenant.is_empty() || client_id.is_empty() {
            return Err(ApiError::Invalid("Tenant ID and client ID are required.".into()));
        }
        let name = format!("intune:{tenant}:{client_id}");
        let secret = if req.secret.is_empty() {
            stored_secret(&app, s.user_id, &name)
                .await?
                .ok_or_else(|| ApiError::Invalid("Enter the client secret.".into()))?
        } else {
            req.secret.clone()
        };
        if req.remember {
            let (nonce, data) = crypto::encrypt(&app.config.secret_key, secret.as_bytes())?;
            sqlx::query(
                "INSERT INTO secrets (user_id, name, nonce, data) VALUES ($1, $2, $3, $4) \
                 ON CONFLICT (user_id, name) DO UPDATE SET nonce = $3, data = $4",
            )
            .bind(s.user_id)
            .bind(&name)
            .bind(nonce)
            .bind(data)
            .execute(&app.db)
            .await?;
        } else {
            sqlx::query("DELETE FROM secrets WHERE user_id = $1 AND name = $2")
                .bind(s.user_id)
                .bind(&name)
                .execute(&app.db)
                .await?;
        }
        secret
    };
    let (connections, user, use_secret) = (app.connections.clone(), s.user_id, req.use_secret);
    // Jobs are keyed by user here: one sign-in at a time.
    let status = app.jobs.start_light(&app, user, user, "Signing in to Microsoft Entra ID", move |job| {
        let ep = Endpoints::default();
        let (auth, token) = if use_secret {
            let token = intune::token_client_secret(&ep, &tenant, &client_id, &secret)?;
            (Auth::ClientSecret { tenant, client_id, secret }, token)
        } else {
            let prompt = intune::device_code_start(&ep, &tenant, &client_id)?;
            job.device_code(Some(DeviceCode {
                user_code: prompt.user_code.clone(),
                verification_uri: prompt.verification_uri.clone(),
            }));
            job.progress(0.0, "Waiting for you to sign in");
            let token = intune::device_code_wait(&ep, &tenant, &client_id, &prompt, &|| job.cancelled())?;
            (Auth::DeviceCode { tenant, client_id }, token)
        };
        connections.set(user, auth, token);
        Ok("Connected".into())
    });
    Ok(Json(status))
}

pub async fn disconnect(State(app): State<App>, s: Session) -> Result<()> {
    app.connections.forget(s.user_id);
    Ok(())
}

#[derive(Deserialize)]
pub struct Named {
    name: String,
}

pub async fn apps(State(app): State<App>, s: Session, Query(q): Query<Named>) -> Result<Json<Vec<ExistingApp>>> {
    let mut graph = app.connections.graph(s.user_id)?;
    blocking(move || Ok(Json(intune::find_apps(&mut graph, &q.name).map_err(ApiError::invalid)?))).await
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct IntuneUpload {
    pub app: IntuneAppSettings,
    /// Update this app instead of creating a new one.
    pub existing: Option<String>,
    /// PNG inside the project used as the app icon.
    pub icon: Option<String>,
}

pub async fn upload(
    State(app): State<App>,
    s: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<IntuneUpload>,
) -> Result<Json<JobStatus>> {
    let existing = match &req.existing {
        Some(e) if !de_core::detection::is_guid(e) => return Err(ApiError::Invalid("Unknown Intune app.".into())),
        e => e.clone(),
    };
    let mut graph = app.connections.graph(s.user_id)?;
    let project = access(&app, &s, id).await?;
    let worker = app.clone();
    let status = app.jobs.start(&app, s.user_id, id, "Preparing the upload", move |job| {
        let folder = project.folder.clone();
        let mut p = open(&folder).map_err(anyhow::Error::from)?;
        crate::tools::generate(&worker, &p).map_err(anyhow::Error::from)?;
        let rule = DetectionRule::load(&p).ok_or_else(|| anyhow!("Set up a detection rule first."))?;
        p.set_setting(SETTINGS_KEY, &serde_json::to_string(&req.app)?)?;
        let icon = match &req.icon {
            Some(relative) => {
                let path = crate::files::resolve(&folder, relative).map_err(anyhow::Error::from)?;
                let bytes = std::fs::read(path)?;
                if !bytes.starts_with(&[0x89, b'P', b'N', b'G']) || bytes.len() > 5 << 20 {
                    return Err(anyhow!("The icon must be a PNG up to 5 MB."));
                }
                Some(bytes)
            }
            None => None,
        };
        let spec = req.app.spec(vec![rule.to_graph()], icon);
        let work = worker.work_dir().join(job.id().to_string());
        std::fs::create_dir_all(&work)?;
        let result = (|| {
            let package = de_core::intunewin::build_encrypted(&folder, SETUP_FILE, &work, &mut |f, text| {
                job.progress(0.02 + f * 0.18, text)
            })?;
            // The package is complete; the project can be edited again.
            drop(project);
            if job.cancelled() {
                return Err(anyhow!("Upload cancelled."));
            }
            intune::upload(
                &mut graph,
                &spec,
                existing.as_deref(),
                &package,
                &mut |f, text| job.progress(0.2 + f * 0.8, text),
                &|| job.cancelled(),
            )
        })();
        let _ = std::fs::remove_dir_all(&work);
        let app_id = result?;
        p.set_setting(APP_ID_KEY, &app_id)?;
        Ok(app_id)
    });
    Ok(Json(status))
}
