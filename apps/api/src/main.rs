mod auth;
mod config;
mod crypto;
mod editor;
mod error;
mod fetch;
mod files;
mod imports;
mod intune;
mod jobs;
mod projects;
mod security;
mod state;
mod tools;
mod uploads;
mod winget;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderName, Request, StatusCode};
use axum::routing::{delete, get, patch, post, put};
use axum::{middleware, Router};
use de_core::catalog::Catalog;
use de_core::paths::AppPaths;
use tower_governor::governor::GovernorConfigBuilder;
use tower_governor::key_extractor::SmartIpKeyExtractor;
use tower_governor::GovernorLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::services::ServeDir;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::state::App;

async fn healthz() -> &'static str {
    "ok"
}

async fn readyz(State(app): State<App>) -> (StatusCode, &'static str) {
    match sqlx::query("SELECT 1").execute(&app.db).await {
        Ok(_) => (StatusCode::OK, "ready"),
        Err(e) => {
            tracing::warn!(error = %e, "database not reachable");
            (StatusCode::SERVICE_UNAVAILABLE, "database not reachable")
        }
    }
}

/// `burst` requests at once, then one every `every_ms`, per client address.
macro_rules! limit {
    ($every_ms:expr, $burst:expr) => {
        GovernorLayer::new(Arc::new(
            GovernorConfigBuilder::default()
                .per_millisecond($every_ms)
                .burst_size($burst)
                .key_extractor(SmartIpKeyExtractor)
                .finish()
                .context("rate limit configuration")?,
        ))
    };
}

fn router(app: App) -> Result<Router> {
    let auth_routes = Router::new()
        .route("/auth/login", get(auth::login))
        .route("/auth/callback", get(auth::callback))
        .route("/auth/dev-login", get(auth::dev_login))
        .layer(limit!(2000, 20));

    let expensive = Router::new()
        .route("/api/projects", post(projects::create))
        .route("/api/projects/{id}/duplicate", post(projects::duplicate))
        .route("/api/projects/{id}/export", get(projects::export))
        .route("/api/projects/{id}/intunewin", post(tools::intunewin))
        .route("/api/projects/{id}/intune-upload", post(intune::upload))
        .route("/api/projects/{id}/runkit", post(tools::runkit))
        .route("/api/projects/{id}/syntax", post(tools::syntax))
        .route("/api/projects/{id}/report.pdf", get(tools::pdf))
        .route("/api/winget/import", post(winget::import))
        .route("/api/winget/manifest", get(winget::manifest))
        .route("/api/intune/connect", post(intune::connect))
        .layer(limit!(1000, 30));

    let api = Router::new()
        .route("/api/me", get(auth::me))
        .route("/api/logout", post(auth::logout))
        .route("/api/prefs", get(tools::get_prefs).put(tools::put_prefs))
        .route("/api/catalog", get(tools::catalog))
        .route("/api/projects", get(projects::list))
        .route("/api/projects/{id}", get(editor::get).delete(projects::delete))
        .route("/api/projects/{id}/operations", post(editor::change))
        .route("/api/projects/{id}/undo", post(editor::undo))
        .route("/api/projects/{id}/redo", post(editor::redo))
        .route("/api/projects/{id}/script", get(tools::script))
        .route("/api/projects/{id}/branding", post(tools::branding))
        .route("/api/projects/{id}/files", get(files::list).post(files::place))
        .route("/api/projects/{id}/file", get(files::download).delete(files::delete))
        .route("/api/projects/{id}/text", get(files::read_text).put(files::write_text))
        .route("/api/conditions/parse", post(editor::parse_condition))
        .route("/api/conditions/build", post(editor::build_condition))
        .route("/api/scripts/{name}", get(tools::helper_script))
        .route("/api/logs", post(tools::read_logs))
        .route("/api/winget/search", get(winget::search))
        .route("/api/intune/disconnect", post(intune::disconnect))
        .route("/api/intune/apps", get(intune::apps))
        .route("/api/jobs/{id}", get(jobs::get))
        .route("/api/jobs/{id}", delete(jobs::cancel))
        .route("/api/jobs/{id}/events", get(jobs::events))
        .route("/api/jobs/{id}/file", get(jobs::file))
        .route("/api/uploads", post(uploads::create))
        .route("/api/uploads/{id}", get(uploads::status).merge(patch(uploads::chunk)))
        .route("/api/{*rest}", put(not_found).get(not_found).post(not_found));

    let request_id = HeaderName::from_static("x-request-id");
    let trace = TraceLayer::new_for_http()
        .make_span_with(|r: &Request<_>| {
            let id = r.headers().get("x-request-id").and_then(|v| v.to_str().ok()).unwrap_or("");
            // The path only: query strings can carry codes and file names.
            tracing::info_span!("request", method = %r.method(), path = %r.uri().path(), request_id = %id)
        })
        .on_response(|res: &axum::http::Response<_>, latency: Duration, _: &tracing::Span| {
            tracing::info!(status = res.status().as_u16(), ms = latency.as_millis() as u64, "request");
        });

    Ok(Router::new()
        .merge(auth_routes)
        .merge(expensive)
        .merge(api)
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .nest_service("/assets", ServeDir::new(app.config.static_dir.join("assets")))
        .fallback(get(security::index))
        .layer(DefaultBodyLimit::max(4 << 20))
        .layer(TimeoutLayer::with_status_code(StatusCode::REQUEST_TIMEOUT, Duration::from_secs(600)))
        .layer(middleware::from_fn(security::headers))
        .layer(trace)
        .layer(PropagateRequestIdLayer::new(request_id.clone()))
        .layer(SetRequestIdLayer::new(request_id, MakeRequestUuid))
        .with_state(app))
}

async fn not_found() -> error::ApiError {
    error::ApiError::NotFound
}

async fn shutdown() {
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    tokio::select! {
        _ = interrupt => {}
        _ = terminate => {}
    }
    tracing::info!("shutting down");
}

#[tokio::main]
async fn main() -> Result<()> {
    // `de-api health` is the container health check; the image has no shell or curl.
    if std::env::args().nth(1).as_deref() == Some("health") {
        let url = format!("http://127.0.0.1:{}/healthz", std::env::var("PORT").unwrap_or_else(|_| "8080".into()));
        reqwest::Client::builder().no_proxy().build()?.get(url).send().await?.error_for_status()?;
        return Ok(());
    }
    tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn,tower_http=info".into()),
        )
        .init();

    let config = config::Config::from_env()?;
    let paths = AppPaths::with_root(&config.resource_dir);
    let catalog = Catalog::load(&paths.psadt_database())?;
    let index_html = std::fs::read_to_string(config.static_dir.join("index.html"))
        .context("STATIC_DIR has no index.html; build the web app first")?;

    let db = sqlx::postgres::PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&config.database_url)
        .await
        .context("connecting to PostgreSQL")?;
    sqlx::migrate!("./migrations").run(&db).await.context("database migration")?;

    let bind = config.bind;
    let app = App::new(config, db.clone(), catalog, paths, index_html)?;
    // Leftovers of jobs from a previous run.
    let _ = std::fs::remove_dir_all(app.work_dir());
    for dir in [app.projects_dir(), app.uploads_dir(), app.work_dir()] {
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            let expired = "DELETE FROM sessions WHERE last_seen < now() - interval '2 hours' \
                           OR created_at < now() - interval '12 hours'";
            if let Err(e) = sqlx::query(expired).execute(&db).await {
                tracing::warn!(error = %e, "session cleanup failed");
            }
        }
    });

    let router = router(app)?;
    let listener = tokio::net::TcpListener::bind(bind).await.with_context(|| format!("binding {bind}"))?;
    tracing::info!(%bind, "listening");
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}
