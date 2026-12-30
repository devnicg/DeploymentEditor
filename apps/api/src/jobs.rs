//! Long-running work: progress over server-sent events, cancellation, result.

use std::collections::HashMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::Response;
use axum::Json;
use serde::Serialize;
use tokio::sync::{watch, Semaphore};
use uuid::Uuid;

use crate::auth::Session;
use crate::error::{ApiError, Result};
use crate::state::App;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum JobState {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
}

#[derive(Clone, Serialize, ts_rs::TS)]
#[ts(export)]
pub struct JobStatus {
    pub id: Uuid,
    pub state: JobState,
    pub progress: f32,
    pub message: String,
    pub device_code: Option<DeviceCode>,
    /// Set when the job produced a file at `/api/jobs/{id}/file`.
    pub file_name: Option<String>,
}

struct Job {
    owner: Uuid,
    project: Uuid,
    kind: String,
    created: Instant,
    status: watch::Sender<JobStatus>,
    cancel: Arc<AtomicBool>,
    file: Mutex<Option<PathBuf>>,
}

/// Handle given to the worker.
#[derive(Clone)]
pub struct JobHandle(Arc<Job>);

impl JobHandle {
    pub fn id(&self) -> Uuid {
        self.0.status.borrow().id
    }
    pub fn cancelled(&self) -> bool {
        self.0.cancel.load(Ordering::Relaxed)
    }
    pub fn progress(&self, progress: f32, message: impl Into<String>) {
        let message = message.into();
        self.0.status.send_modify(|s| {
            s.progress = progress;
            s.message = message;
        });
    }
    pub fn device_code(&self, code: Option<DeviceCode>) {
        self.0.status.send_modify(|s| s.device_code = code);
    }
    pub fn file(&self, path: PathBuf) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string());
        *self.0.file.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
        self.0.status.send_modify(|s| s.file_name = name);
    }
    fn finish(&self, result: Result<String, String>) {
        self.0.status.send_modify(|s| {
            s.device_code = None;
            match result {
                Ok(m) => {
                    s.state = JobState::Done;
                    s.progress = 1.0;
                    s.message = m;
                }
                Err(m) => {
                    s.state = JobState::Failed;
                    s.message = m;
                }
            }
        });
    }
}

#[derive(Clone, Default)]
pub struct Jobs(Arc<Mutex<HashMap<Uuid, Arc<Job>>>>);

impl Jobs {
    fn get(&self, id: Uuid, user: Uuid) -> Result<Arc<Job>> {
        let map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&id).filter(|j| j.owner == user).cloned().ok_or(ApiError::NotFound)
    }

    /// Start `work` on a blocking thread. One running job of a kind per project; a
    /// second request while it runs returns the running job (idempotent start).
    pub fn start(
        &self,
        app: &App,
        owner: Uuid,
        project: Uuid,
        message: &str,
        work: impl FnOnce(&JobHandle) -> anyhow::Result<String> + Send + 'static,
    ) -> JobStatus {
        self.spawn(app, Some(app.heavy.clone()), owner, project, message, work)
    }

    /// For work that mostly waits (sign-in): no heavy-work slot.
    pub fn start_light(
        &self,
        app: &App,
        owner: Uuid,
        key: Uuid,
        message: &str,
        work: impl FnOnce(&JobHandle) -> anyhow::Result<String> + Send + 'static,
    ) -> JobStatus {
        self.spawn(app, None, owner, key, message, work)
    }

    fn spawn(
        &self,
        app: &App,
        heavy: Option<Arc<Semaphore>>,
        owner: Uuid,
        project: Uuid,
        message: &str,
        work: impl FnOnce(&JobHandle) -> anyhow::Result<String> + Send + 'static,
    ) -> JobStatus {
        let handle = {
            let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
            // Forget finished jobs and their files after an hour.
            map.retain(|id, j| {
                let keep =
                    j.status.borrow().state == JobState::Running || j.created.elapsed() < Duration::from_secs(3600);
                if !keep {
                    let _ = std::fs::remove_dir_all(app.work_dir().join(id.to_string()));
                }
                keep
            });
            if let Some(j) = map
                .values()
                .find(|j| j.project == project && j.kind == message && j.status.borrow().state == JobState::Running)
            {
                return j.status.borrow().clone();
            }
            let id = Uuid::new_v4();
            let status = JobStatus {
                id,
                state: JobState::Running,
                progress: 0.0,
                message: message.into(),
                device_code: None,
                file_name: None,
            };
            let job = Arc::new(Job {
                owner,
                project,
                kind: message.into(),
                created: Instant::now(),
                status: watch::Sender::new(status),
                cancel: Arc::default(),
                file: Mutex::new(None),
            });
            map.insert(id, job.clone());
            JobHandle(job)
        };
        let status = handle.0.status.borrow().clone();
        tokio::spawn(async move {
            let permit = match heavy {
                Some(h) => h.acquire_owned().await.ok(),
                None => None,
            };
            let worker = handle.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                work(&worker).map_err(|e| format!("{e:#}"))
            })
            .await
            .unwrap_or_else(|_| Err("The job stopped unexpectedly.".into()));
            if let Err(e) = &result {
                tracing::warn!(job = %handle.id(), error = %e, "job failed");
            }
            handle.finish(result);
        });
        status
    }
}

pub async fn get(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<Json<JobStatus>> {
    let job = app.jobs.get(id, s.user_id)?;
    let status = job.status.borrow().clone();
    Ok(Json(status))
}

pub async fn events(
    State(app): State<App>,
    s: Session,
    Path(id): Path<Uuid>,
) -> Result<Sse<impl futures_util::Stream<Item = std::result::Result<Event, Infallible>>>> {
    let rx = app.jobs.get(id, s.user_id)?.status.subscribe();
    let stream = futures_util::stream::unfold((rx, true, false), |(mut rx, first, done)| async move {
        if done || (!first && rx.changed().await.is_err()) {
            return None;
        }
        let status = rx.borrow_and_update().clone();
        let done = status.state != JobState::Running;
        let event = Event::default().json_data(&status).unwrap_or_default();
        Some((Ok(event), (rx, false, done)))
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

pub async fn cancel(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<()> {
    app.jobs.get(id, s.user_id)?.cancel.store(true, Ordering::Relaxed);
    Ok(())
}

pub async fn file(State(app): State<App>, s: Session, Path(id): Path<Uuid>) -> Result<Response> {
    let path = app.jobs.get(id, s.user_id)?.file.lock().unwrap_or_else(|e| e.into_inner()).clone();
    crate::files::attachment(&path.ok_or(ApiError::NotFound)?).await
}
