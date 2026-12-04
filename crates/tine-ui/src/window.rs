use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::glib::translate::IntoGlib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use libadwaita::subclass::prelude::*;
use tine_core::{
    compute_graph_layout, AppState, CommitDetail, CommitSummary, FileChangeStatus, GraphRowLayout,
    RefInfo, RefKind, RepoEvent, RepoHandle, RepoService, RepoSnapshot, UpdateInfo,
    CHECK_INTERVAL_SECS,
};

use crate::graph_cell::GraphCell;

#[derive(Clone)]
struct CommitRowData {
    commit: CommitSummary,
    graph: GraphRowLayout,
    total_lanes: usize,
}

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
        pub commits_count_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub ref_filter_entry: TemplateChild<gtk4::SearchEntry>,
        #[template_child]
        pub branches_list: TemplateChild<gtk4::ListBox>,
        #[template_child]
        pub remotes_list: TemplateChild<gtk4::ListBox>,
        #[template_child]
        pub tags_list: TemplateChild<gtk4::ListBox>,

        #[template_child]
        pub commits_list_view: TemplateChild<gtk4::ListView>,
        #[template_child]
        pub detail_summary_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub detail_author_avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub detail_author_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub detail_sha_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub detail_parents_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub detail_body_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub changed_files_list: TemplateChild<gtk4::ListBox>,
        #[template_child]
        pub diff_text_view: TemplateChild<gtk4::TextView>,

        pub repo_handle: OnceCell<RepoHandle>,
        pub commits_store: OnceCell<gio::ListStore>,
        pub app_state: RefCell<AppState>,
        pub all_refs: RefCell<Vec<RefInfo>>,
        pub selected_commit_id: RefCell<Option<String>>,
        pub selected_author_email: RefCell<Option<String>>,
        pub pending_update: RefCell<Option<UpdateInfo>>,
        pub avatar_textures: RefCell<HashMap<String, gdk::Texture>>,
        pub requested_avatars: RefCell<HashSet<String>>,
        pub row_avatars: RefCell<Vec<glib::WeakRef<adw::Avatar>>>,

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
            obj.setup_diff_tags();
            obj.setup_commits_list();
            obj.setup_ref_filter();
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

        let refresh_action = gio::SimpleAction::new("refresh", None);
        let win_weak = self.downgrade();
        refresh_action.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                if let Some(handle) = win.imp().repo_handle.get() {
                    handle.refresh();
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
    }

    fn setup_diff_tags(&self) {
        let buffer = self.imp().diff_text_view.buffer();
        let tag_table = buffer.tag_table();

        let add_tag = gtk4::TextTag::builder()
            .name("diff-add")
            .foreground("#57e389")
            .paragraph_background_rgba(&gdk::RGBA::new(0.18, 0.76, 0.49, 0.14))
            .build();
        let del_tag = gtk4::TextTag::builder()
            .name("diff-del")
            .foreground("#ff7b63")
            .paragraph_background_rgba(&gdk::RGBA::new(0.88, 0.11, 0.14, 0.14))
            .build();
        let hunk_tag = gtk4::TextTag::builder()
            .name("diff-hunk")
            .foreground("#62a0ea")
            .paragraph_background_rgba(&gdk::RGBA::new(0.21, 0.52, 0.89, 0.12))
            .build();
        let header_tag = gtk4::TextTag::builder()
            .name("diff-header")
            .foreground("#c061cb")
            .weight(pango::Weight::Bold.into_glib())
            .build();

        tag_table.add(&add_tag);
        tag_table.add(&del_tag);
        tag_table.add(&hunk_tag);
        tag_table.add(&header_tag);
    }

    fn setup_commits_list(&self) {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk4::SingleSelection::new(Some(store.clone()));

        let factory = gtk4::SignalListItemFactory::new();
        let win_weak_setup = self.downgrade();
        factory.connect_setup(move |_, list_item| {
            let Some(item) = list_item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };

            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            row.add_css_class("commit-row");

            let graph = GraphCell::new();

            let refs_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            refs_box.set_valign(gtk4::Align::Center);

            let summary = gtk4::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .valign(gtk4::Align::Center)
                .ellipsize(pango::EllipsizeMode::End)
                .build();

            let author_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            author_box.set_valign(gtk4::Align::Center);

            let avatar = adw::Avatar::new(20, None, true);
            if let Some(win) = win_weak_setup.upgrade() {
                win.imp().row_avatars.borrow_mut().push(avatar.downgrade());
            }

            let author = gtk4::Label::builder()
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .width_chars(14)
                .build();
            author.add_css_class("caption");
            author.add_css_class("dim-label");

            author_box.append(&avatar);
            author_box.append(&author);

            let date = gtk4::Label::builder()
                .xalign(1.0)
                .width_chars(10)
                .valign(gtk4::Align::Center)
                .build();
            date.add_css_class("caption");
            date.add_css_class("dim-label");
            date.add_css_class("commit-date");

            let sha = gtk4::Label::builder()
                .xalign(1.0)
                .width_chars(7)
                .valign(gtk4::Align::Center)
                .build();
            sha.add_css_class("caption");
            sha.add_css_class("dim-label");
            sha.add_css_class("commit-sha");

            row.append(&graph);
            row.append(&refs_box);
            row.append(&summary);
            row.append(&author_box);
            row.append(&date);
            row.append(&sha);

            item.set_child(Some(&row));
        });

        let win_weak_bind = self.downgrade();
        factory.connect_bind(move |_, list_item| {
            let Some(item) = list_item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let Some(boxed) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                return;
            };
            let Some(row) = item.child().and_downcast::<gtk4::Box>() else {
                return;
            };

            let row_data = boxed.borrow::<CommitRowData>();
            let commit = &row_data.commit;

            let Some(graph) = row.first_child().and_downcast::<GraphCell>() else {
                return;
            };
            graph.set_layout(row_data.graph.clone(), row_data.total_lanes);

            let Some(refs_box) = graph.next_sibling().and_downcast::<gtk4::Box>() else {
                return;
            };
            while let Some(child) = refs_box.first_child() {
                refs_box.remove(&child);
            }
            for r in &commit.refs {
                let pill = gtk4::Label::new(Some(&r.name));
                pill.add_css_class("ref-pill");
                match r.kind {
                    RefKind::LocalBranch => {
                        pill.add_css_class("ref-local");
                        if r.is_head {
                            pill.add_css_class("ref-head");
                        }
                    }
                    RefKind::RemoteBranch => pill.add_css_class("ref-remote"),
                    RefKind::Tag => pill.add_css_class("ref-tag"),
                }
                refs_box.append(&pill);
            }

            let Some(summary) = refs_box.next_sibling().and_downcast::<gtk4::Label>() else {
                return;
            };
            summary.set_label(&commit.summary);

            let Some(author_box) = summary.next_sibling().and_downcast::<gtk4::Box>() else {
                return;
            };
            if let Some(avatar) = author_box.first_child().and_downcast::<adw::Avatar>() {
                let email_key = commit.author_email.trim().to_lowercase();
                avatar.set_text(Some(&commit.author_name));
                avatar.set_widget_name(&email_key);
                let custom_tex = win_weak_bind
                    .upgrade()
                    .and_then(|win| win.imp().avatar_textures.borrow().get(&email_key).cloned());
                avatar.set_custom_image(custom_tex.as_ref());

                if let Some(author) = avatar.next_sibling().and_downcast::<gtk4::Label>() {
                    author.set_label(&commit.author_name);
                }
            }

            if let Some(date) = author_box.next_sibling().and_downcast::<gtk4::Label>() {
                let now = AppState::now_unix() as i64;
                date.set_label(&format_relative_time(commit.timestamp, now));
                if let Some(sha) = date.next_sibling().and_downcast::<gtk4::Label>() {
                    sha.set_label(&commit.short_id);
                }
            }
        });

        let win_weak = self.downgrade();
        selection.connect_selected_item_notify(move |sel| {
            let Some(win) = win_weak.upgrade() else {
                return;
            };
            let Some(boxed) = sel.selected_item().and_downcast::<glib::BoxedAnyObject>() else {
                return;
            };
            let commit = boxed.borrow::<CommitRowData>().commit.clone();
            win.select_commit(commit);
        });

        let imp = self.imp();
        imp.commits_list_view.set_model(Some(&selection));
        imp.commits_list_view.set_factory(Some(&factory));
        let _ = imp.commits_store.set(store);
    }

    fn setup_ref_filter(&self) {
        let win_weak = self.downgrade();
        self.imp()
            .ref_filter_entry
            .connect_search_changed(move |_| {
                if let Some(win) = win_weak.upgrade() {
                    win.rebuild_sidebar_refs();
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

    fn rebuild_sidebar_refs(&self) {
        let imp = self.imp();
        let query = imp.ref_filter_entry.text().to_lowercase();

        clear_list_box(&imp.branches_list);
        clear_list_box(&imp.remotes_list);
        clear_list_box(&imp.tags_list);

        for r in imp.all_refs.borrow().iter() {
            if !query.is_empty() && !r.name.to_lowercase().contains(&query) {
                continue;
            }

            let label_text = if r.is_head {
                format!("✓ {}", r.name)
            } else {
                r.name.clone()
            };
            let label = gtk4::Label::builder()
                .label(&label_text)
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .margin_top(4)
                .margin_bottom(4)
                .margin_start(8)
                .margin_end(8)
                .build();
            if r.is_head {
                label.add_css_class("heading");
            }

            match r.kind {
                RefKind::LocalBranch => imp.branches_list.append(&label),
                RefKind::RemoteBranch => imp.remotes_list.append(&label),
                RefKind::Tag => imp.tags_list.append(&label),
            }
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

    /// Dispatch opening a Git repository to the background `RepoService`.
    pub fn open_repository(&self, path: PathBuf) {
        if let Some(handle) = self.imp().repo_handle.get() {
            handle.open_repo(path);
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
            RepoEvent::CommitDetailLoaded(detail) => {
                self.apply_commit_detail(detail);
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
                self.show_toast(&msg);
            }
        }
    }

    fn apply_repo_snapshot(&self, snapshot: RepoSnapshot) {
        let imp = self.imp();
        let subtitle = match &snapshot.summary.head_branch {
            Some(branch) => format!("{} — {}", branch, snapshot.summary.root_path.display()),
            None => snapshot.summary.root_path.display().to_string(),
        };

        imp.window_title.set_title(&snapshot.summary.name);
        imp.window_title.set_subtitle(&subtitle);
        imp.refresh_button.set_sensitive(true);
        imp.commits_count_label
            .set_label(&format!("All Commits ({})", snapshot.commits.len()));

        imp.all_refs.replace(snapshot.refs);
        self.rebuild_sidebar_refs();

        if let Some(store) = imp.commits_store.get() {
            store.remove_all();
            let graph_rows = compute_graph_layout(&snapshot.commits);
            let total_lanes = graph_rows.iter().map(|r| r.lane_count).max().unwrap_or(1);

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

            let first_commit = snapshot.commits.first().cloned();
            for (commit, graph) in snapshot.commits.into_iter().zip(graph_rows) {
                store.append(&glib::BoxedAnyObject::new(CommitRowData {
                    commit,
                    graph,
                    total_lanes,
                }));
            }
            if let Some(commit) = first_commit {
                self.select_commit(commit);
            }
        }

        imp.main_stack.set_visible_child_name("repo");
        self.show_toast(&format!("Repositorio '{}' cargado", snapshot.summary.name));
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

        if imp.selected_author_email.borrow().as_deref() == Some(email_key.as_str()) {
            imp.detail_author_avatar.set_custom_image(Some(&texture));
        }

        imp.row_avatars.borrow_mut().retain(|weak| {
            let Some(avatar) = weak.upgrade() else {
                return false;
            };
            if avatar.widget_name() == email_key.as_str() {
                avatar.set_custom_image(Some(&texture));
            }
            true
        });
    }

    fn select_commit(&self, commit: CommitSummary) {
        let imp = self.imp();
        let email_key = commit.author_email.trim().to_lowercase();
        imp.selected_commit_id.replace(Some(commit.id.clone()));
        imp.selected_author_email.replace(Some(email_key.clone()));

        imp.detail_summary_label.set_label(&commit.summary);
        imp.detail_author_avatar.set_text(Some(&commit.author_name));
        let custom_tex = imp.avatar_textures.borrow().get(&email_key).cloned();
        imp.detail_author_avatar
            .set_custom_image(custom_tex.as_ref());

        let rel_time = format_relative_time(commit.timestamp, AppState::now_unix() as i64);
        imp.detail_author_label.set_label(&format!(
            "{} <{}>  ·  {}",
            commit.author_name, commit.author_email, rel_time
        ));
        imp.detail_sha_label
            .set_label(&format!("SHA: {}", commit.id));

        let parents_text = if commit.parent_ids.is_empty() {
            "Parents: (commit raíz)".to_string()
        } else {
            let shorts: Vec<String> = commit
                .parent_ids
                .iter()
                .map(|p| p.chars().take(7).collect())
                .collect();
            format!("Parents: {}", shorts.join(", "))
        };
        imp.detail_parents_label.set_label(&parents_text);
        let has_body = !commit.body.trim().is_empty();
        imp.detail_body_label.set_visible(has_body);
        imp.detail_body_label.set_label(&commit.body);

        clear_list_box(&imp.changed_files_list);
        imp.diff_text_view
            .buffer()
            .set_text("Cargando cambios del commit…");

        if let Some(handle) = imp.repo_handle.get() {
            handle.load_commit_detail(commit.id);
        }
    }

    fn apply_commit_detail(&self, detail: CommitDetail) {
        let imp = self.imp();
        if imp.selected_commit_id.borrow().as_deref() != Some(detail.commit_id.as_str()) {
            return;
        }

        clear_list_box(&imp.changed_files_list);
        for file in detail.files {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            row.set_margin_top(6);
            row.set_margin_bottom(6);
            row.set_margin_start(10);
            row.set_margin_end(10);

            let badge = gtk4::Label::new(Some(file.status.short_label()));
            badge.add_css_class("status-badge");
            match file.status {
                FileChangeStatus::Added => badge.add_css_class("status-added"),
                FileChangeStatus::Modified => badge.add_css_class("status-modified"),
                FileChangeStatus::Deleted => badge.add_css_class("status-deleted"),
                FileChangeStatus::Renamed | FileChangeStatus::Copied => {
                    badge.add_css_class("status-renamed");
                }
                FileChangeStatus::Other(_) => {}
            }

            let path_label = gtk4::Label::builder()
                .label(&file.path)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::Middle)
                .build();

            row.append(&badge);
            row.append(&path_label);
            imp.changed_files_list.append(&row);
        }

        let buffer = imp.diff_text_view.buffer();
        buffer.set_text("");
        if detail.diff.trim().is_empty() {
            buffer.set_text("(Sin diferencias textuales para este commit)");
        } else {
            let mut end_iter = buffer.end_iter();
            for line in detail.diff.split_inclusive('\n') {
                let tag_name = if line.starts_with("diff --git")
                    || line.starts_with("index ")
                    || line.starts_with("--- ")
                    || line.starts_with("+++ ")
                {
                    Some("diff-header")
                } else if line.starts_with("@@") {
                    Some("diff-hunk")
                } else if line.starts_with('+') {
                    Some("diff-add")
                } else if line.starts_with('-') {
                    Some("diff-del")
                } else {
                    None
                };

                if let Some(tag) = tag_name {
                    buffer.insert_with_tags_by_name(&mut end_iter, line, &[tag]);
                } else {
                    buffer.insert(&mut end_iter, line);
                }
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

fn clear_list_box(list: &gtk4::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

fn format_relative_time(timestamp: i64, now_unix: i64) -> String {
    let diff = now_unix.saturating_sub(timestamp);
    if diff < 60 {
        "ahora".to_string()
    } else if diff < 3_600 {
        format!("hace {} min", diff / 60)
    } else if diff < 86_400 {
        format!("hace {} h", diff / 3_600)
    } else if diff < 172_800 {
        "ayer".to_string()
    } else if diff < 2_592_000 {
        format!("hace {} d", diff / 86_400)
    } else if diff < 31_536_000 {
        format!("hace {} mes", diff / 2_592_000)
    } else {
        let years = diff / 31_536_000;
        if years == 1 {
            "hace 1 año".to_string()
        } else {
            format!("hace {years} años")
        }
    }
}
