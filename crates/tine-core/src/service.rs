use std::path::{Path, PathBuf};
use std::thread;

use async_channel::{Receiver, Sender};

use crate::avatar::fetch_avatar_bytes;
use crate::git::cli::GitCliRunner;
use crate::git::reader::{GitReader, DEFAULT_COMMIT_LIMIT};
use crate::github::{self, GithubProfile};
use crate::model::{CommitDetail, CommitSummary, RepoSnapshot, WorkingTreeStatus};
use crate::stats::{discover_git_repos, PersonalRepoData, StatsCommitEntry};
use crate::updater::{check_for_updates, download_and_apply_update, UpdateInfo, CURRENT_VERSION};

/// Commands sent from the UI thread to the background `RepoService`.
#[derive(Debug, Clone)]
pub enum RepoCommand {
    OpenRepo {
        path: PathBuf,
    },
    Refresh {
        path: PathBuf,
    },
    LoadMoreCommits {
        path: PathBuf,
        skip: usize,
        limit: usize,
    },
    LoadCommitDetail {
        path: PathBuf,
        commit_id: String,
    },
    LoadRepoStats {
        path: PathBuf,
    },
    LoadPersonalStats {
        repo_paths: Vec<PathBuf>,
        scan_roots: Vec<PathBuf>,
    },
    LoadGithubProfile,
    SaveGithubToken {
        token: String,
    },
    ClearGithubToken,
    LoadWorkingTree {
        path: PathBuf,
    },
    LoadWorkingFileDiff {
        path: PathBuf,
        file_path: String,
        staged: bool,
        is_untracked: bool,
    },
    StageFile {
        path: PathBuf,
        file_path: String,
    },
    StageAll {
        path: PathBuf,
    },
    UnstageFile {
        path: PathBuf,
        file_path: String,
    },
    UnstageAll {
        path: PathBuf,
    },
    DiscardFile {
        path: PathBuf,
        file_path: String,
        is_untracked: bool,
    },
    CreateCommit {
        path: PathBuf,
        message: String,
        amend: bool,
    },
    Checkout {
        path: PathBuf,
        target: String,
    },
    CreateBranch {
        path: PathBuf,
        name: String,
        start_point: String,
    },
    DeleteBranch {
        path: PathBuf,
        name: String,
    },
    CreateTag {
        path: PathBuf,
        name: String,
        target: String,
    },
    CherryPick {
        path: PathBuf,
        commit_id: String,
    },
    LoadAvatars {
        emails: Vec<String>,
    },
    CheckUpdates {
        force: bool,
    },
    InstallUpdate(UpdateInfo),
    Shutdown,
}

/// Events emitted by the background `RepoService` back to the UI thread.
#[derive(Debug, Clone)]
pub enum RepoEvent {
    RepoLoaded(RepoSnapshot),
    MoreCommitsLoaded {
        repo_path: PathBuf,
        commits: Vec<CommitSummary>,
        has_more: bool,
    },
    CommitDetailLoaded {
        repo_path: PathBuf,
        detail: CommitDetail,
    },
    RepoStatsLoaded {
        repo_path: PathBuf,
        entries: Vec<StatsCommitEntry>,
    },
    PersonalStatsLoaded {
        default_identity: Vec<String>,
        repos: Vec<PersonalRepoData>,
    },
    GithubProfileLoaded(GithubProfile),
    GithubDisconnected,
    GithubError(String),
    WorkingTreeLoaded {
        repo_path: PathBuf,
        status: WorkingTreeStatus,
    },
    WorkingFileDiffLoaded {
        repo_path: PathBuf,
        file_path: String,
        staged: bool,
        diff: String,
    },
    RemoteWebUrlLoaded {
        repo_path: PathBuf,
        url: Option<String>,
    },
    ActionCompleted {
        repo_path: PathBuf,
        message: String,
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

    pub fn load_more_commits(&self, path: PathBuf, skip: usize, limit: usize) {
        self.send(RepoCommand::LoadMoreCommits { path, skip, limit });
    }

    pub fn load_commit_detail(&self, path: PathBuf, commit_id: String) {
        self.send(RepoCommand::LoadCommitDetail { path, commit_id });
    }

    pub fn load_repo_stats(&self, path: PathBuf) {
        self.send(RepoCommand::LoadRepoStats { path });
    }

    pub fn load_personal_stats(&self, repo_paths: Vec<PathBuf>, scan_roots: Vec<PathBuf>) {
        self.send(RepoCommand::LoadPersonalStats {
            repo_paths,
            scan_roots,
        });
    }

    pub fn load_github_profile(&self) {
        self.send(RepoCommand::LoadGithubProfile);
    }

    pub fn save_github_token(&self, token: String) {
        self.send(RepoCommand::SaveGithubToken { token });
    }

    pub fn clear_github_token(&self) {
        self.send(RepoCommand::ClearGithubToken);
    }

    pub fn load_working_tree(&self, path: PathBuf) {
        self.send(RepoCommand::LoadWorkingTree { path });
    }

    pub fn load_working_file_diff(
        &self,
        path: PathBuf,
        file_path: String,
        staged: bool,
        is_untracked: bool,
    ) {
        self.send(RepoCommand::LoadWorkingFileDiff {
            path,
            file_path,
            staged,
            is_untracked,
        });
    }

    pub fn stage_file(&self, path: PathBuf, file_path: String) {
        self.send(RepoCommand::StageFile { path, file_path });
    }

    pub fn stage_all(&self, path: PathBuf) {
        self.send(RepoCommand::StageAll { path });
    }

    pub fn unstage_file(&self, path: PathBuf, file_path: String) {
        self.send(RepoCommand::UnstageFile { path, file_path });
    }

    pub fn unstage_all(&self, path: PathBuf) {
        self.send(RepoCommand::UnstageAll { path });
    }

    pub fn discard_file(&self, path: PathBuf, file_path: String, is_untracked: bool) {
        self.send(RepoCommand::DiscardFile {
            path,
            file_path,
            is_untracked,
        });
    }

    pub fn create_commit(&self, path: PathBuf, message: String, amend: bool) {
        self.send(RepoCommand::CreateCommit {
            path,
            message,
            amend,
        });
    }

    pub fn checkout(&self, path: PathBuf, target: String) {
        self.send(RepoCommand::Checkout { path, target });
    }

    pub fn create_branch(&self, path: PathBuf, name: String, start_point: String) {
        self.send(RepoCommand::CreateBranch {
            path,
            name,
            start_point,
        });
    }

    pub fn delete_branch(&self, path: PathBuf, name: String) {
        self.send(RepoCommand::DeleteBranch { path, name });
    }

    pub fn create_tag(&self, path: PathBuf, name: String, target: String) {
        self.send(RepoCommand::CreateTag { path, name, target });
    }

    pub fn cherry_pick(&self, path: PathBuf, commit_id: String) {
        self.send(RepoCommand::CherryPick { path, commit_id });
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
                        let root = snapshot.summary.root_path.clone();
                        let _ = evt_tx.send(RepoEvent::RepoLoaded(snapshot)).await;
                        emit_working_tree(&cli, &evt_tx, &root).await;
                        let url = cli.remote_web_url(&root).await;
                        let _ = evt_tx
                            .send(RepoEvent::RemoteWebUrlLoaded {
                                repo_path: root,
                                url,
                            })
                            .await;
                    }
                    Err(msg) => {
                        let _ = evt_tx.send(RepoEvent::Error(msg)).await;
                    }
                }
            }
            RepoCommand::LoadMoreCommits { path, skip, limit } => {
                match load_commits_page(path.clone(), skip, limit).await {
                    Ok((commits, has_more)) => {
                        let _ = evt_tx
                            .send(RepoEvent::MoreCommitsLoaded {
                                repo_path: path,
                                commits,
                                has_more,
                            })
                            .await;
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
            RepoCommand::LoadPersonalStats {
                repo_paths,
                scan_roots,
            } => {
                let tx = evt_tx.clone();
                let cli_clone = cli.clone();
                tokio::spawn(async move {
                    let default_identity = cli_clone.global_user_identity().await;
                    let mut all_paths = repo_paths;
                    if !scan_roots.is_empty() {
                        let discovered = tokio::task::spawn_blocking(move || {
                            let mut out = Vec::new();
                            for root in scan_roots {
                                out.extend(discover_git_repos(&root, 4, 80));
                            }
                            out
                        })
                        .await
                        .unwrap_or_default();
                        for p in discovered {
                            if !all_paths.contains(&p) {
                                all_paths.push(p);
                            }
                        }
                    }

                    let mut repos = Vec::new();
                    for path in all_paths {
                        if !path.exists() {
                            continue;
                        }
                        if let Ok(entries) = cli_clone.personal_stats_entries(&path).await {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("Repositorio")
                                .to_string();
                            let primary_language = cli_clone.primary_language(&path).await;
                            repos.push(PersonalRepoData {
                                name,
                                path,
                                primary_language,
                                entries,
                            });
                        }
                    }
                    let _ = tx
                        .send(RepoEvent::PersonalStatsLoaded {
                            default_identity,
                            repos,
                        })
                        .await;
                });
            }
            RepoCommand::LoadGithubProfile => {
                let tx = evt_tx.clone();
                tokio::spawn(async move {
                    let Some(token) = github::load_token() else {
                        let _ = tx.send(RepoEvent::GithubDisconnected).await;
                        return;
                    };
                    match github::fetch_profile(&token).await {
                        Ok(profile) => {
                            let _ = tx.send(RepoEvent::GithubProfileLoaded(profile)).await;
                        }
                        Err(err) => {
                            let _ = tx.send(RepoEvent::GithubError(err.to_string())).await;
                        }
                    }
                });
            }
            RepoCommand::SaveGithubToken { token } => {
                let tx = evt_tx.clone();
                tokio::spawn(async move {
                    if let Err(err) = github::save_token(&token) {
                        let _ = tx.send(RepoEvent::GithubError(err.to_string())).await;
                        return;
                    }
                    match github::fetch_profile(&token).await {
                        Ok(profile) => {
                            let _ = tx.send(RepoEvent::GithubProfileLoaded(profile)).await;
                        }
                        Err(err) => {
                            let _ = tx.send(RepoEvent::GithubError(err.to_string())).await;
                        }
                    }
                });
            }
            RepoCommand::ClearGithubToken => match github::clear_token() {
                Ok(()) => {
                    let _ = evt_tx.send(RepoEvent::GithubDisconnected).await;
                }
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::GithubError(err.to_string())).await;
                }
            },
            RepoCommand::LoadWorkingTree { path } => {
                emit_working_tree(&cli, &evt_tx, &path).await;
            }
            RepoCommand::LoadWorkingFileDiff {
                path,
                file_path,
                staged,
                is_untracked,
            } => match cli
                .working_file_diff(&path, &file_path, staged, is_untracked)
                .await
            {
                Ok(diff) => {
                    let _ = evt_tx
                        .send(RepoEvent::WorkingFileDiffLoaded {
                            repo_path: path,
                            file_path,
                            staged,
                            diff,
                        })
                        .await;
                }
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                }
            },
            RepoCommand::StageFile { path, file_path } => {
                match cli.stage_file(&path, &file_path).await {
                    Ok(()) => emit_working_tree(&cli, &evt_tx, &path).await,
                    Err(err) => {
                        let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                    }
                }
            }
            RepoCommand::StageAll { path } => match cli.stage_all(&path).await {
                Ok(()) => emit_working_tree(&cli, &evt_tx, &path).await,
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                }
            },
            RepoCommand::UnstageFile { path, file_path } => {
                match cli.unstage_file(&path, &file_path).await {
                    Ok(()) => emit_working_tree(&cli, &evt_tx, &path).await,
                    Err(err) => {
                        let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                    }
                }
            }
            RepoCommand::UnstageAll { path } => match cli.unstage_all(&path).await {
                Ok(()) => emit_working_tree(&cli, &evt_tx, &path).await,
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                }
            },
            RepoCommand::DiscardFile {
                path,
                file_path,
                is_untracked,
            } => match cli.discard_file(&path, &file_path, is_untracked).await {
                Ok(()) => {
                    let _ = evt_tx
                        .send(RepoEvent::ActionCompleted {
                            repo_path: path.clone(),
                            message: format!("Cambios descartados en '{file_path}'"),
                        })
                        .await;
                    emit_working_tree(&cli, &evt_tx, &path).await;
                }
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                }
            },
            RepoCommand::CreateCommit {
                path,
                message,
                amend,
            } => match cli.create_commit(&path, &message, amend).await {
                Ok(()) => {
                    let note = if amend {
                        "Commit enmendado correctamente".to_string()
                    } else {
                        "Commit creado correctamente".to_string()
                    };
                    reload_after_write(&cli, &evt_tx, &path, note).await;
                }
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                }
            },
            RepoCommand::Checkout { path, target } => match cli.checkout(&path, &target).await {
                Ok(()) => {
                    reload_after_write(&cli, &evt_tx, &path, format!("Cambiado a '{target}'"))
                        .await;
                }
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                }
            },
            RepoCommand::CreateBranch {
                path,
                name,
                start_point,
            } => match cli.create_branch(&path, &name, &start_point).await {
                Ok(()) => {
                    reload_after_write(&cli, &evt_tx, &path, format!("Rama '{name}' creada")).await;
                }
                Err(err) => {
                    let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                }
            },
            RepoCommand::DeleteBranch { path, name } => {
                match cli.delete_branch(&path, &name).await {
                    Ok(()) => {
                        reload_after_write(
                            &cli,
                            &evt_tx,
                            &path,
                            format!("Rama '{name}' eliminada"),
                        )
                        .await;
                    }
                    Err(err) => {
                        let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                    }
                }
            }
            RepoCommand::CreateTag { path, name, target } => {
                match cli.create_tag(&path, &name, &target).await {
                    Ok(()) => {
                        reload_after_write(&cli, &evt_tx, &path, format!("Tag '{name}' creado"))
                            .await;
                    }
                    Err(err) => {
                        let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                    }
                }
            }
            RepoCommand::CherryPick { path, commit_id } => {
                match cli.cherry_pick(&path, &commit_id).await {
                    Ok(()) => {
                        let short: String = commit_id.chars().take(7).collect();
                        reload_after_write(
                            &cli,
                            &evt_tx,
                            &path,
                            format!("Cherry-pick de {short} aplicado"),
                        )
                        .await;
                    }
                    Err(err) => {
                        let _ = evt_tx.send(RepoEvent::Error(err.to_string())).await;
                    }
                }
            }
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

async fn load_commits_page(
    path: PathBuf,
    skip: usize,
    limit: usize,
) -> Result<(Vec<CommitSummary>, bool), String> {
    tokio::task::spawn_blocking(move || {
        let reader = GitReader::open(&path)?;
        let refs = reader.list_refs()?;
        reader.list_commits_page(&refs, skip, limit)
    })
    .await
    .map_err(|err| format!("error interno del worker: {err}"))?
    .map_err(|err| err.to_string())
}

async fn emit_working_tree(cli: &GitCliRunner, evt_tx: &Sender<RepoEvent>, path: &Path) {
    match cli.working_tree_status(path).await {
        Ok(status) => {
            let _ = evt_tx
                .send(RepoEvent::WorkingTreeLoaded {
                    repo_path: path.to_path_buf(),
                    status,
                })
                .await;
        }
        Err(err) => {
            tracing::debug!(%err, "failed to load working tree status");
        }
    }
}

async fn reload_after_write(
    cli: &GitCliRunner,
    evt_tx: &Sender<RepoEvent>,
    path: &Path,
    message: String,
) {
    let _ = evt_tx
        .send(RepoEvent::ActionCompleted {
            repo_path: path.to_path_buf(),
            message,
        })
        .await;
    if let Ok(snapshot) = load_snapshot(path.to_path_buf()).await {
        let _ = evt_tx.send(RepoEvent::RepoLoaded(snapshot)).await;
    }
    emit_working_tree(cli, evt_tx, path).await;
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
