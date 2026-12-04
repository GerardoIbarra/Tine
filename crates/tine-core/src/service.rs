use std::path::PathBuf;
use std::thread;

use async_channel::{Receiver, Sender};

use crate::avatar::fetch_avatar_bytes;
use crate::git::cli::GitCliRunner;
use crate::git::reader::{GitReader, DEFAULT_COMMIT_LIMIT};
use crate::model::{CommitDetail, RepoSnapshot};
use crate::stats::StatsCommitEntry;
use crate::updater::{check_for_updates, download_and_apply_update, UpdateInfo, CURRENT_VERSION};

/// Commands sent from the UI thread to the background `RepoService`.
#[derive(Debug, Clone)]
pub enum RepoCommand {
    OpenRepo { path: PathBuf },
    Refresh { path: PathBuf },
    LoadCommitDetail { path: PathBuf, commit_id: String },
    LoadRepoStats { path: PathBuf },
    LoadAvatars { emails: Vec<String> },
    CheckUpdates { force: bool },
    InstallUpdate(UpdateInfo),
    Shutdown,
}

/// Events emitted by the background `RepoService` back to the UI thread.
#[derive(Debug, Clone)]
pub enum RepoEvent {
    RepoLoaded(RepoSnapshot),
    CommitDetailLoaded {
        repo_path: PathBuf,
        detail: CommitDetail,
    },
    RepoStatsLoaded {
        repo_path: PathBuf,
        entries: Vec<StatsCommitEntry>,
    },
    AvatarLoaded {
        email: String,
        bytes: Vec<u8>,
    },
    UpdateAvailable(UpdateInfo),
    UpdateUpToDate,
    UpdateInstalled {
        exe_path: PathBuf,
        version: String,
    },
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

    pub fn refresh(&self, path: PathBuf) {
        self.send(RepoCommand::Refresh { path });
    }

    pub fn load_commit_detail(&self, path: PathBuf, commit_id: String) {
        self.send(RepoCommand::LoadCommitDetail { path, commit_id });
    }

    pub fn load_repo_stats(&self, path: PathBuf) {
        self.send(RepoCommand::LoadRepoStats { path });
    }

    pub fn load_avatars(&self, emails: Vec<String>) {
        if !emails.is_empty() {
            self.send(RepoCommand::LoadAvatars { emails });
        }
    }

    pub fn check_updates(&self, force: bool) {
        self.send(RepoCommand::CheckUpdates { force });
    }

    pub fn install_update(&self, info: UpdateInfo) {
        self.send(RepoCommand::InstallUpdate(info));
    }

    pub fn shutdown(&self) {
        self.send(RepoCommand::Shutdown);
    }
}

/// Background worker owning the Tokio runtime for all Git I/O and update checks.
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
    let cli = GitCliRunner::new();

    while let Ok(cmd) = cmd_rx.recv().await {
        match cmd {
            RepoCommand::OpenRepo { path } | RepoCommand::Refresh { path } => {
                match load_snapshot(path).await {
                    Ok(snapshot) => {
                        let _ = evt_tx.send(RepoEvent::RepoLoaded(snapshot)).await;
                    }
                    Err(msg) => {
                        let _ = evt_tx.send(RepoEvent::Error(msg)).await;
                    }
                }
            }
            RepoCommand::LoadCommitDetail { path, commit_id } => {
                match cli.commit_detail(&path, &commit_id).await {
                    Ok(detail) => {
                        let _ = evt_tx
                            .send(RepoEvent::CommitDetailLoaded {
                                repo_path: path,
                                detail,
                            })
                            .await;
                    }
                    Err(err) => {
                        let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                    }
                }
            }
            RepoCommand::LoadRepoStats { path } => match cli.repo_stats_entries(&path).await {
                Ok(entries) => {
                    let _ = evt_tx
                        .send(RepoEvent::RepoStatsLoaded {
                            repo_path: path,
                            entries,
                        })
                        .await;
                }
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                }
            },
            RepoCommand::LoadAvatars { emails } => {
                let tx = evt_tx.clone();
                tokio::spawn(async move {
                    for email in emails {
                        if let Some(bytes) = fetch_avatar_bytes(&email).await {
                            if tx
                                .send(RepoEvent::AvatarLoaded { email, bytes })
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                });
            }
            RepoCommand::CheckUpdates { force } => match check_for_updates(CURRENT_VERSION).await {
                Ok(Some(info)) => {
                    let _ = evt_tx.send(RepoEvent::UpdateAvailable(info)).await;
                }
                Ok(None) => {
                    if force {
                        let _ = evt_tx.send(RepoEvent::UpdateUpToDate).await;
                    }
                }
                Err(err) => {
                    tracing::debug!(%err, "update check failed");
                    if force {
                        let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                    }
                }
            },
            RepoCommand::InstallUpdate(info) => {
                let version = info.version.clone();
                match download_and_apply_update(&info).await {
                    Ok(exe_path) => {
                        let _ = evt_tx
                            .send(RepoEvent::UpdateInstalled { exe_path, version })
                            .await;
                    }
                    Err(err) => {
                        let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                    }
                }
            }
            RepoCommand::Shutdown => break,
        }
    }
}

async fn load_snapshot(path: PathBuf) -> Result<RepoSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        let reader = GitReader::open(&path)?;
        reader.snapshot(DEFAULT_COMMIT_LIMIT)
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
            RepoEvent::RepoLoaded(snapshot) => {
                assert_eq!(snapshot.summary.root_path, dir.path());
                assert!(!snapshot.summary.is_bare);
            }
            other => panic!("unexpected event: {other:?}"),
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
