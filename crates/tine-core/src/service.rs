use std::path::PathBuf;
use std::thread;

use async_channel::{Receiver, Sender};

use crate::git::reader::GitReader;
use crate::model::RepoSummary;

/// Commands sent from the UI thread to the background `RepoService`.
#[derive(Debug, Clone)]
pub enum RepoCommand {
    OpenRepo { path: PathBuf },
    Refresh,
    Shutdown,
}

/// Events emitted by the background `RepoService` back to the UI thread.
#[derive(Debug, Clone)]
pub enum RepoEvent {
    RepoOpened(RepoSummary),
    Error(String),
}

/// Lightweight, cloneable handle used by the UI to dispatch commands to `RepoService`.
#[derive(Debug, Clone)]
pub struct RepoHandle {
    cmd_tx: Sender<RepoCommand>,
}

impl RepoHandle {
    pub fn send(&self, cmd: RepoCommand) {
        if let Err(err) = self.cmd_tx.try_send(cmd) {
            tracing::warn!(%err, "failed to enqueue RepoCommand");
        }
    }

    pub fn open_repo(&self, path: PathBuf) {
        self.send(RepoCommand::OpenRepo { path });
    }

    pub fn refresh(&self) {
        self.send(RepoCommand::Refresh);
    }

    pub fn shutdown(&self) {
        self.send(RepoCommand::Shutdown);
    }
}

/// Background worker owning the Tokio runtime for all Git I/O.
pub struct RepoService;

impl RepoService {
    /// Spawn the background worker thread and return `(RepoHandle, Receiver<RepoEvent>)`.
    pub fn spawn() -> (RepoHandle, Receiver<RepoEvent>) {
        let (cmd_tx, cmd_rx) = async_channel::unbounded::<RepoCommand>();
        let (evt_tx, evt_rx) = async_channel::unbounded::<RepoEvent>();

        let spawn_result = thread::Builder::new()
            .name("tine-core-worker".to_string())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = evt_tx.send_blocking(RepoEvent::Error(format!(
                            "no se pudo iniciar el runtime asíncrono: {err}"
                        )));
                        return;
                    }
                };

                runtime.block_on(run_loop(cmd_rx, evt_tx));
            });

        if let Err(err) = spawn_result {
            tracing::error!(%err, "failed to spawn tine-core-worker thread");
        }

        (RepoHandle { cmd_tx }, evt_rx)
    }
}

async fn run_loop(cmd_rx: Receiver<RepoCommand>, evt_tx: Sender<RepoEvent>) {
    let mut current_path: Option<PathBuf> = None;

    while let Ok(cmd) = cmd_rx.recv().await {
        match cmd {
            RepoCommand::OpenRepo { path } => {
                let target = path.clone();
                match load_summary(target).await {
                    Ok(summary) => {
                        current_path = Some(summary.root_path.clone());
                        let _ = evt_tx.send(RepoEvent::RepoOpened(summary)).await;
                    }
                    Err(msg) => {
                        let _ = evt_tx.send(RepoEvent::Error(msg)).await;
                    }
                }
            }
            RepoCommand::Refresh => {
                if let Some(path) = current_path.clone() {
                    match load_summary(path).await {
                        Ok(summary) => {
                            let _ = evt_tx.send(RepoEvent::RepoOpened(summary)).await;
                        }
                        Err(msg) => {
                            let _ = evt_tx.send(RepoEvent::Error(msg)).await;
                        }
                    }
                }
            }
            RepoCommand::Shutdown => break,
        }
    }
}

async fn load_summary(path: PathBuf) -> Result<RepoSummary, String> {
    tokio::task::spawn_blocking(move || {
        let reader = GitReader::open(&path)?;
        reader.summary()
    })
    .await
    .map_err(|err| format!("error interno del worker: {err}"))?
    .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_repo_via_command_channel() {
        let dir = tempfile::tempdir().expect("create temp dir");
        gix::init(dir.path()).expect("init git repo");

        let (handle, evt_rx) = RepoService::spawn();
        handle.open_repo(dir.path().to_path_buf());

        let event = evt_rx.recv_blocking().expect("receive event");
        match event {
            RepoEvent::RepoOpened(summary) => {
                assert_eq!(summary.root_path, dir.path());
                assert!(!summary.is_bare);
            }
            RepoEvent::Error(err) => panic!("unexpected error event: {err}"),
        }

        handle.shutdown();
    }

    #[test]
    fn emits_error_event_for_non_repo() {
        let dir = tempfile::tempdir().expect("create temp dir");

        let (handle, evt_rx) = RepoService::spawn();
        handle.open_repo(dir.path().to_path_buf());

        let event = evt_rx.recv_blocking().expect("receive event");
        assert!(matches!(event, RepoEvent::Error(_)));

        handle.shutdown();
    }
}
