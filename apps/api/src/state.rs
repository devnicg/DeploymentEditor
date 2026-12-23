use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use de_core::catalog::Catalog;
use de_core::paths::AppPaths;
use openidconnect::core::CoreProviderMetadata;
use uuid::Uuid;

use crate::config::Config;
use crate::intune::Connections;
use crate::jobs::Jobs;

#[derive(Clone)]
pub struct App {
    pub config: Arc<Config>,
    pub db: sqlx::PgPool,
    pub catalog: Arc<Catalog>,
    pub paths: Arc<AppPaths>,
    pub index_html: Arc<str>,
    pub oidc_metadata: Arc<tokio::sync::OnceCell<CoreProviderMetadata>>,
    pub oidc_http: openidconnect::reqwest::Client,
    /// One writer per project folder at a time.
    locks: Arc<Mutex<HashMap<Uuid, Arc<tokio::sync::Mutex<()>>>>>,
    pub jobs: Jobs,
    pub connections: Connections,
    /// Limits CPU- and disk-heavy work (packaging, archives, imports).
    pub heavy: Arc<tokio::sync::Semaphore>,
}

impl App {
    pub fn new(
        config: Config,
        db: sqlx::PgPool,
        catalog: Catalog,
        paths: AppPaths,
        index_html: String,
    ) -> anyhow::Result<Self> {
        let oidc_http = openidconnect::reqwest::ClientBuilder::new()
            // Following redirects would allow request forgery.
            .redirect(openidconnect::reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(15))
            .build()?;
        Ok(Self {
            config: Arc::new(config),
            db,
            catalog: Arc::new(catalog),
            paths: Arc::new(paths),
            index_html: index_html.into(),
            oidc_metadata: Arc::default(),
            oidc_http,
            locks: Arc::default(),
            jobs: Jobs::default(),
            connections: Connections::default(),
            heavy: Arc::new(tokio::sync::Semaphore::new(2)),
        })
    }

    pub fn project_lock(&self, id: Uuid) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.locks.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(id).or_default().clone()
    }

    pub fn projects_dir(&self) -> std::path::PathBuf {
        self.config.data_dir.join("projects")
    }
    pub fn uploads_dir(&self) -> std::path::PathBuf {
        self.config.data_dir.join("uploads")
    }
    pub fn work_dir(&self) -> std::path::PathBuf {
        self.config.data_dir.join("tmp")
    }
}
