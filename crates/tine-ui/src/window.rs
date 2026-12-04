use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use libadwaita::subclass::prelude::*;
use tine_core::{
    AppState, CommitDetail, RepoEvent, RepoHandle, RepoService, RepoSnapshot, UpdateInfo,
    CHECK_INTERVAL_SECS,
};

use crate::personal_stats::TinePersonalStatsView;
use crate::repo_view::{clear_list_box, SharedAvatarCache, TineRepoView};

mod imp {
    use super::*;

    #[derive(Default, gtk4::CompositeTemplate)]
    #[template(resource = "/io/github/gerardoibarra/Tine/ui/window.ui")]
    pub struct TineWindow {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub refresh_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub update_revealer: TemplateChild<gtk4::Revealer>,
        #[template_child]
        pub update_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub update_action_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub main_stack: TemplateChild<gtk4::Stack>,
        #[template_child]
        pub recent_repos_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub recent_repos_list: TemplateChild<gtk4::ListBox>,
        #[template_child]
        pub tab_view: TemplateChild<adw::TabView>,

        pub repo_handle: OnceCell<RepoHandle>,
        pub app_state: RefCell<AppState>,
        pub pending_update: RefCell<Option<UpdateInfo>>,
        pub avatar_textures: SharedAvatarCache,
        pub requested_avatars: RefCell<HashSet<String>>,

        #[allow(deprecated)]
        pub file_chooser: RefCell<Option<gtk4::FileChooserNative>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TineWindow {
        const NAME: &'static str = "TineWindow";
        type Type = super::TineWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TineWindow {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_actions();
            obj.setup_tabs();
            obj.setup_service();
            obj.load_recent_repos();
            obj.maybe_check_updates();
        }
    }

    impl WidgetImpl for TineWindow {}

    impl WindowImpl for TineWindow {
        fn close_request(&self) -> glib::Propagation {
            if let Some(handle) = self.repo_handle.get() {
                handle.shutdown();
            }
            self.parent_close_request()
        }
    }

    impl ApplicationWindowImpl for TineWindow {}
    impl AdwApplicationWindowImpl for TineWindow {}
}

glib::wrapper! {
    pub struct TineWindow(ObjectSubclass<imp::TineWindow>)
        @extends adw::ApplicationWindow, gtk4::ApplicationWindow, gtk4::Window, gtk4::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk4::Accessible, gtk4::Buildable,
                    gtk4::ConstraintTarget, gtk4::Native, gtk4::Root, gtk4::ShortcutManager;
}

impl TineWindow {
    pub fn new(app: &adw::Application) -> Self {
        glib::Object::builder().property("application", app).build()
    }

    fn setup_actions(&self) {
        let open_action = gio::SimpleAction::new("open-repo", None);
        let win_weak = self.downgrade();
        open_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                win.prompt_open_repository();
            }
        });
        self.add_action(&open_action);

        let personal_stats_action = gio::SimpleAction::new("personal-stats", None);
        let win_weak = self.downgrade();
        personal_stats_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                win.open_personal_stats_tab();
            }
        });
        self.add_action(&personal_stats_action);

        let close_tab_action = gio::SimpleAction::new("close-tab", None);
        let win_weak = self.downgrade();
        close_tab_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                let tab_view = &win.imp().tab_view;
                if let Some(page) = tab_view.selected_page() {
                    tab_view.close_page(&page);
                }
            }
        });
        self.add_action(&close_tab_action);

        let refresh_action = gio::SimpleAction::new("refresh", None);
        let win_weak = self.downgrade();
        refresh_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                if let Some(view) = win.active_repo_view() {
                    view.refresh();
                } else if win.active_personal_stats_view().is_some() {
                    win.reload_personal_stats();
                }
            }
        });
        self.add_action(&refresh_action);

        let check_updates_action = gio::SimpleAction::new("check-updates", None);
        let win_weak = self.downgrade();
        check_updates_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                if let Some(handle) = win.imp().repo_handle.get() {
                    win.show_toast("Buscando actualizaciones…");
                    handle.check_updates(true);
                }
            }
        });
        self.add_action(&check_updates_action);

        let apply_update_action = gio::SimpleAction::new("apply-update", None);
        let win_weak = self.downgrade();
        apply_update_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                win.trigger_pending_update();
            }
        });
        self.add_action(&apply_update_action);

        let dismiss_update_action = gio::SimpleAction::new("dismiss-update", None);
        let win_weak = self.downgrade();
        dismiss_update_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                win.dismiss_pending_update();
            }
        });
        self.add_action(&dismiss_update_action);

        let scan_folder_action = gio::SimpleAction::new("scan-repos-folder", None);
        let win_weak = self.downgrade();
        scan_folder_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                win.prompt_scan_repos_folder();
            }
        });
        self.add_action(&scan_folder_action);

        let clear_scans_action = gio::SimpleAction::new("clear-scan-roots", None);
        let win_weak = self.downgrade();
        clear_scans_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                win.clear_scan_roots();
            }
        });
        self.add_action(&clear_scans_action);
    }

    fn setup_tabs(&self) {
        let imp = self.imp();
        let win_weak = self.downgrade();
        imp.tab_view.connect_selected_page_notify(move |_| {
            if let Some(win) = win_weak.upgrade() {
                win.sync_header_with_active_tab();
            }
        });

        let win_weak = self.downgrade();
        imp.tab_view.connect_n_pages_notify(move |tab_view| {
            let Some(win) = win_weak.upgrade() else {
                return;
            };
            if tab_view.n_pages() == 0 {
                win.imp().main_stack.set_visible_child_name("welcome");
                win.sync_header_with_active_tab();
            }
        });
    }

    fn setup_service(&self) {
        let (handle, evt_rx) = RepoService::spawn();
        let _ = self.imp().repo_handle.set(handle);

        let win_weak = self.downgrade();
        glib::spawn_future_local(async move {
            while let Ok(event) = evt_rx.recv().await {
                let Some(win) = win_weak.upgrade() else {
                    break;
                };
                win.handle_repo_event(event);
            }
        });
    }

    fn load_recent_repos(&self) {
        let state = AppState::load();
        self.imp().app_state.replace(state);
        self.rebuild_recent_repos_list();
    }

    fn maybe_check_updates(&self) {
        let now = AppState::now_unix();
        let should_check = self
            .imp()
            .app_state
            .borrow()
            .should_check_updates(now, CHECK_INTERVAL_SECS);
        if should_check {
            {
                let mut state = self.imp().app_state.borrow_mut();
                state.last_update_check_unix = Some(now);
                let _ = state.save();
            }
            if let Some(handle) = self.imp().repo_handle.get() {
                handle.check_updates(false);
            }
        }
    }

    #[allow(deprecated)]
    fn trigger_pending_update(&self) {
        let Some(info) = self.imp().pending_update.borrow().clone() else {
            return;
        };

        if info.can_self_update {
            self.imp().update_action_button.set_sensitive(false);
            self.imp().update_action_button.set_label("Actualizando…");
            if let Some(handle) = self.imp().repo_handle.get() {
                handle.install_update(info);
            }
        } else {
            gtk4::show_uri(Some(self), &info.release_url, gdk::CURRENT_TIME);
        }
    }

    fn dismiss_pending_update(&self) {
        let imp = self.imp();
        if let Some(info) = imp.pending_update.borrow_mut().take() {
            let mut state = imp.app_state.borrow_mut();
            state.dismissed_update_version = Some(info.version);
            let _ = state.save();
        }
        imp.update_revealer.set_reveal_child(false);
    }

    fn rebuild_recent_repos_list(&self) {
        let imp = self.imp();
        clear_list_box(&imp.recent_repos_list);

        let recent_repos = imp.app_state.borrow().recent_repos.clone();
        imp.recent_repos_box.set_visible(!recent_repos.is_empty());

        for path in recent_repos {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Repositorio");
            let subtitle = path.display().to_string();

            let row = adw::ActionRow::builder()
                .title(name)
                .subtitle(&subtitle)
                .activatable(true)
                .build();
            row.add_suffix(&gtk4::Image::from_icon_name("go-next-symbolic"));

            let win_weak = self.downgrade();
            row.connect_activated(move |_| {
                if let Some(win) = win_weak.upgrade() {
                    win.open_repository(path.clone());
                }
            });

            imp.recent_repos_list.append(&row);
        }
    }

    /// Show a folder chooser compatible with both GTK 4.8 (Debian 12) and GTK 4.16+ (Flatpak).
    #[allow(deprecated)]
    fn prompt_open_repository(&self) {
        let dialog = gtk4::FileChooserNative::builder()
            .title("Abrir repositorio Git")
            .transient_for(self)
            .modal(true)
            .action(gtk4::FileChooserAction::SelectFolder)
            .accept_label("Abrir")
            .cancel_label("Cancelar")
            .build();

        let win_weak = self.downgrade();
        dialog.connect_response(move |dialog, response| {
            if response == gtk4::ResponseType::Accept {
                if let Some(path) = dialog.file().and_then(|f| f.path()) {
                    if let Some(win) = win_weak.upgrade() {
                        win.open_repository(path);
                    }
                }
            }
            if let Some(win) = win_weak.upgrade() {
                win.imp().file_chooser.borrow_mut().take();
            }
        });

        dialog.show();
        self.imp().file_chooser.replace(Some(dialog));
    }

    #[allow(deprecated)]
    fn prompt_scan_repos_folder(&self) {
        let dialog = gtk4::FileChooserNative::builder()
            .title("Seleccionar carpeta de repositorios")
            .transient_for(self)
            .modal(true)
            .action(gtk4::FileChooserAction::SelectFolder)
            .accept_label("Escanear")
            .cancel_label("Cancelar")
            .build();

        let win_weak = self.downgrade();
        dialog.connect_response(move |dialog, response| {
            if response == gtk4::ResponseType::Accept {
                if let Some(path) = dialog.file().and_then(|f| f.path()) {
                    if let Some(win) = win_weak.upgrade() {
                        win.add_scan_root(path);
                    }
                }
            }
            if let Some(win) = win_weak.upgrade() {
                win.imp().file_chooser.borrow_mut().take();
            }
        });

        dialog.show();
        self.imp().file_chooser.replace(Some(dialog));
    }

    fn add_scan_root(&self, path: PathBuf) {
        {
            let mut state = self.imp().app_state.borrow_mut();
            if !state.scan_roots.contains(&path) {
                state.scan_roots.push(path);
                if let Err(err) = state.save() {
                    tracing::warn!(%err, "failed to persist scan_roots");
                }
            }
        }
        self.reload_personal_stats();
    }

    fn clear_scan_roots(&self) {
        {
            let mut state = self.imp().app_state.borrow_mut();
            state.scan_roots.clear();
            if let Err(err) = state.save() {
                tracing::warn!(%err, "failed to persist cleared scan_roots");
            }
        }
        self.show_toast("Carpetas escaneadas eliminadas");
        self.reload_personal_stats();
    }

    /// Dispatch opening a Git repository to the background `RepoService`.
    pub fn open_repository(&self, path: PathBuf) {
        if let Some(handle) = self.imp().repo_handle.get() {
            handle.open_repo(path);
        }
    }

    fn active_repo_view(&self) -> Option<TineRepoView> {
        self.imp()
            .tab_view
            .selected_page()
            .and_then(|page| page.child().downcast::<TineRepoView>().ok())
    }

    fn active_personal_stats_view(&self) -> Option<TinePersonalStatsView> {
        self.imp()
            .tab_view
            .selected_page()
            .and_then(|page| page.child().downcast::<TinePersonalStatsView>().ok())
    }

    fn find_personal_stats_tab(&self) -> Option<(adw::TabPage, TinePersonalStatsView)> {
        let tab_view = &self.imp().tab_view;
        for idx in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(idx);
            if let Ok(view) = page.child().downcast::<TinePersonalStatsView>() {
                return Some((page, view));
            }
        }
        None
    }

    fn collect_known_repo_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let tab_view = &self.imp().tab_view;
        for idx in 0..tab_view.n_pages() {
            if let Ok(view) = tab_view.nth_page(idx).child().downcast::<TineRepoView>() {
                let p = view.root_path();
                if !p.as_os_str().is_empty() && !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
        for p in &self.imp().app_state.borrow().recent_repos {
            if !paths.contains(p) {
                paths.push(p.clone());
            }
        }
        paths
    }

    fn open_personal_stats_tab(&self) {
        let imp = self.imp();
        if let Some((page, _)) = self.find_personal_stats_tab() {
            imp.tab_view.set_selected_page(&page);
        } else if let Some(handle) = imp.repo_handle.get().cloned() {
            let view = TinePersonalStatsView::new(handle);
            let page = imp.tab_view.append(&view);
            page.set_title("Mis estadísticas");
            page.set_tooltip("Estadísticas personales entre tus repositorios");
            imp.tab_view.set_selected_page(&page);
        }
        imp.main_stack.set_visible_child_name("repo");
        self.sync_header_with_active_tab();
        self.reload_personal_stats();
    }

    fn reload_personal_stats(&self) {
        let paths = self.collect_known_repo_paths();
        let scan_roots = self.imp().app_state.borrow().scan_roots.clone();
        if let Some(handle) = self.imp().repo_handle.get() {
            handle.load_github_profile();
            if !paths.is_empty() || !scan_roots.is_empty() {
                handle.load_personal_stats(paths, scan_roots);
            }
        }
    }

    fn find_tab_by_path(&self, path: &Path) -> Option<(adw::TabPage, TineRepoView)> {
        let tab_view = &self.imp().tab_view;
        for idx in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(idx);
            if let Ok(view) = page.child().downcast::<TineRepoView>() {
                if view.root_path() == path {
                    return Some((page, view));
                }
            }
        }
        None
    }

    fn sync_header_with_active_tab(&self) {
        let imp = self.imp();
        if let Some(view) = self.active_repo_view() {
            imp.window_title.set_title(&view.repo_name());
            imp.window_title.set_subtitle(&view.subtitle());
            imp.refresh_button.set_sensitive(true);
        } else if self.active_personal_stats_view().is_some() {
            imp.window_title.set_title("Mis estadísticas");
            imp.window_title
                .set_subtitle("Resumen personal multi-repositorio");
            imp.refresh_button.set_sensitive(true);
        } else {
            imp.window_title.set_title("Tine");
            imp.window_title.set_subtitle("Sin repositorio abierto");
            imp.refresh_button.set_sensitive(false);
        }
    }

    fn handle_repo_event(&self, event: RepoEvent) {
        match event {
            RepoEvent::RepoLoaded(snapshot) => {
                {
                    let mut state = self.imp().app_state.borrow_mut();
                    state.record_repo(snapshot.summary.root_path.clone());
                    if let Err(err) = state.save() {
                        tracing::warn!(%err, "failed to persist AppState");
                    }
                }
                self.rebuild_recent_repos_list();
                self.apply_repo_snapshot(snapshot);
            }
            RepoEvent::MoreCommitsLoaded {
                repo_path,
                commits,
                has_more,
            } => {
                let mut emails_to_fetch = Vec::new();
                {
                    let mut requested = self.imp().requested_avatars.borrow_mut();
                    for commit in &commits {
                        let key = commit.author_email.trim().to_lowercase();
                        if !key.is_empty() && requested.insert(key.clone()) {
                            emails_to_fetch.push(key);
                            if emails_to_fetch.len() >= 50 {
                                break;
                            }
                        }
                    }
                }
                if let Some(handle) = self.imp().repo_handle.get() {
                    handle.load_avatars(emails_to_fetch);
                }
                if let Some((_, view)) = self.find_tab_by_path(&repo_path) {
                    view.append_commits_page(commits, has_more);
                }
            }
            RepoEvent::CommitDetailLoaded { repo_path, detail } => {
                self.apply_commit_detail(&repo_path, detail);
            }
            RepoEvent::RepoStatsLoaded { repo_path, entries } => {
                if let Some((_, view)) = self.find_tab_by_path(&repo_path) {
                    view.apply_stats_entries(entries);
                }
            }
            RepoEvent::PersonalStatsLoaded {
                default_identity,
                repos,
            } => {
                let scan_count = self.imp().app_state.borrow().scan_roots.len();
                if let Some((_, view)) = self.find_personal_stats_tab() {
                    view.apply_data(default_identity, repos, scan_count);
                }
            }
            RepoEvent::GithubProfileLoaded(profile) => {
                if let Some((_, view)) = self.find_personal_stats_tab() {
                    view.apply_github_profile(profile);
                }
            }
            RepoEvent::GithubDisconnected => {
                if let Some((_, view)) = self.find_personal_stats_tab() {
                    view.apply_github_disconnected();
                }
            }
            RepoEvent::GithubError(msg) => {
                if let Some((_, view)) = self.find_personal_stats_tab() {
                    view.apply_github_error(&msg);
                }
                self.show_toast(&msg);
            }
            RepoEvent::WorkingTreeLoaded { repo_path, status } => {
                if let Some((_, view)) = self.find_tab_by_path(&repo_path) {
                    view.apply_working_tree(status);
                }
            }
            RepoEvent::WorkingFileDiffLoaded {
                repo_path,
                file_path,
                staged,
                diff,
            } => {
                if let Some((_, view)) = self.find_tab_by_path(&repo_path) {
                    view.apply_working_file_diff(&file_path, staged, &diff);
                }
            }
            RepoEvent::RemoteWebUrlLoaded { repo_path, url } => {
                if let Some((_, view)) = self.find_tab_by_path(&repo_path) {
                    view.set_remote_web_url(url);
                }
            }
            RepoEvent::ActionCompleted { repo_path, message } => {
                if let Some((_, view)) = self.find_tab_by_path(&repo_path) {
                    view.on_action_completed();
                }
                self.show_toast(&message);
            }
            RepoEvent::AvatarLoaded { email, bytes } => {
                self.apply_avatar_loaded(email, bytes);
            }
            RepoEvent::UpdateAvailable(info) => {
                self.present_update_banner(info);
            }
            RepoEvent::UpdateUpToDate => {
                self.show_toast("Ya tienes la última versión de Tine");
            }
            RepoEvent::UpdateInstalled { exe_path, version } => {
                self.show_toast(&format!("Actualizado a v{version}, reiniciando…"));
                if let Err(err) = Command::new(&exe_path).spawn() {
                    tracing::error!(%err, "failed to relaunch updated binary");
                    self.show_toast("Actualizado. Cierra y vuelve a abrir Tine.");
                    return;
                }
                if let Some(app) = self.application() {
                    app.quit();
                }
            }
            RepoEvent::Error(msg) => {
                tracing::warn!(%msg, "repo service reported an error");
                self.imp().update_action_button.set_sensitive(true);
                if let Some(view) = self.active_repo_view() {
                    view.reset_loading_more();
                }
                self.show_toast(&msg);
            }
        }
    }

    fn apply_repo_snapshot(&self, snapshot: RepoSnapshot) {
        let imp = self.imp();
        let repo_name = snapshot.summary.name.clone();
        let root_path = snapshot.summary.root_path.clone();

        // Queue avatar downloads for any newly seen author emails across tabs.
        let mut emails_to_fetch = Vec::new();
        {
            let mut requested = imp.requested_avatars.borrow_mut();
            for commit in &snapshot.commits {
                let key = commit.author_email.trim().to_lowercase();
                if !key.is_empty() && requested.insert(key.clone()) {
                    emails_to_fetch.push(key);
                    if emails_to_fetch.len() >= 50 {
                        break;
                    }
                }
            }
        }
        if let Some(handle) = imp.repo_handle.get() {
            handle.load_avatars(emails_to_fetch);
        }

        if let Some((page, view)) = self.find_tab_by_path(&root_path) {
            view.apply_snapshot(snapshot);
            page.set_title(&repo_name);
            page.set_tooltip(&root_path.display().to_string());
            imp.tab_view.set_selected_page(&page);
        } else if let Some(handle) = imp.repo_handle.get().cloned() {
            let view = TineRepoView::new(handle, Rc::clone(&imp.avatar_textures));
            view.apply_snapshot(snapshot);
            let page = imp.tab_view.append(&view);
            page.set_title(&repo_name);
            page.set_tooltip(&root_path.display().to_string());
            imp.tab_view.set_selected_page(&page);
        }

        imp.main_stack.set_visible_child_name("repo");
        self.sync_header_with_active_tab();
        self.show_toast(&format!("Repositorio '{repo_name}' cargado"));
    }

    fn apply_commit_detail(&self, repo_path: &Path, detail: CommitDetail) {
        if let Some((_, view)) = self.find_tab_by_path(repo_path) {
            view.apply_commit_detail(detail);
        }
    }

    fn apply_avatar_loaded(&self, email: String, bytes: Vec<u8>) {
        let email_key = email.trim().to_lowercase();
        let Ok(texture) = gdk::Texture::from_bytes(&glib::Bytes::from(&bytes)) else {
            return;
        };

        let imp = self.imp();
        imp.avatar_textures
            .borrow_mut()
            .insert(email_key.clone(), texture.clone());

        for idx in 0..imp.tab_view.n_pages() {
            if let Ok(view) = imp
                .tab_view
                .nth_page(idx)
                .child()
                .downcast::<TineRepoView>()
            {
                view.apply_avatar_loaded(&email_key, &texture);
            }
        }
    }

    fn present_update_banner(&self, info: UpdateInfo) {
        let imp = self.imp();
        if imp.app_state.borrow().dismissed_update_version.as_deref() == Some(info.version.as_str())
        {
            return;
        }

        imp.update_label
            .set_label(&format!("Nueva versión {} disponible", info.tag_name));
        let action_label = if info.can_self_update {
            "Actualizar ahora"
        } else {
            "Ver versión"
        };
        imp.update_action_button.set_label(action_label);
        imp.update_action_button.set_sensitive(true);
        imp.pending_update.replace(Some(info));
        imp.update_revealer.set_reveal_child(true);
    }

    fn show_toast(&self, message: &str) {
        let toast = adw::Toast::new(message);
        self.imp().toast_overlay.add_toast(toast);
    }
}
