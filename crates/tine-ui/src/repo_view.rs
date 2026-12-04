use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::glib::translate::IntoGlib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use tine_core::{
    compute_repo_stats, list_contributors, parse_side_by_side_diff, AppState, CommitDetail,
    CommitSummary, DateRangePreset, DiffLineKind, DiffSideLine, FileChangeStatus,
    GraphLayoutEngine, GraphRowLayout, RefInfo, RefKind, RepoHandle, RepoSnapshot,
    StatsCommitEntry, StatsFilter, WorkingFile, WorkingTreeStatus, DEFAULT_COMMIT_LIMIT,
};

use crate::graph_cell::GraphCell;
use crate::stats_chart::StatsBarChart;

pub type SharedAvatarCache = Rc<RefCell<HashMap<String, gdk::Texture>>>;

#[derive(Clone)]
struct CommitRowData {
    commit: CommitSummary,
    graph: GraphRowLayout,
    total_lanes: Rc<Cell<usize>>,
}

mod imp {
    use super::*;

    #[derive(Default, gtk4::CompositeTemplate)]
    #[template(resource = "/io/github/gerardoibarra/Tine/ui/repo_view.ui")]
    pub struct TineRepoView {
        #[template_child]
        pub nav_changes_button: TemplateChild<gtk4::ToggleButton>,
        #[template_child]
        pub nav_history_button: TemplateChild<gtk4::ToggleButton>,
        #[template_child]
        pub nav_stats_button: TemplateChild<gtk4::ToggleButton>,
        #[template_child]
        pub main_view_stack: TemplateChild<gtk4::Stack>,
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
        pub commits_scroll: TemplateChild<gtk4::ScrolledWindow>,
        #[template_child]
        pub commits_list_view: TemplateChild<gtk4::ListView>,
        #[template_child]
        pub commits_load_more_bar: TemplateChild<gtk4::Box>,
        #[template_child]
        pub commits_load_more_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub commits_load_more_button: TemplateChild<gtk4::Button>,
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
        pub inspector_stack: TemplateChild<gtk4::Stack>,
        #[template_child]
        pub diff_mode_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub diff_split_button: TemplateChild<gtk4::ToggleButton>,
        #[template_child]
        pub diff_mode_stack: TemplateChild<gtk4::Stack>,
        #[template_child]
        pub diff_left_scroll: TemplateChild<gtk4::ScrolledWindow>,
        #[template_child]
        pub diff_left_view: TemplateChild<gtk4::TextView>,
        #[template_child]
        pub diff_right_scroll: TemplateChild<gtk4::ScrolledWindow>,
        #[template_child]
        pub diff_right_view: TemplateChild<gtk4::TextView>,
        #[template_child]
        pub diff_text_view: TemplateChild<gtk4::TextView>,

        #[template_child]
        pub wt_staged_header: TemplateChild<gtk4::Label>,
        #[template_child]
        pub wt_unstage_all_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub wt_staged_list: TemplateChild<gtk4::ListBox>,
        #[template_child]
        pub wt_unstaged_header: TemplateChild<gtk4::Label>,
        #[template_child]
        pub wt_stage_all_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub wt_unstaged_list: TemplateChild<gtk4::ListBox>,
        #[template_child]
        pub wt_commit_summary_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub wt_commit_body_view: TemplateChild<gtk4::TextView>,
        #[template_child]
        pub wt_amend_check: TemplateChild<gtk4::CheckButton>,
        #[template_child]
        pub wt_commit_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub wt_diff_title_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub wt_diff_view: TemplateChild<gtk4::TextView>,

        #[template_child]
        pub stats_date_dropdown: TemplateChild<gtk4::DropDown>,
        #[template_child]
        pub stats_custom_dates_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub stats_from_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub stats_to_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub stats_contributor_dropdown: TemplateChild<gtk4::DropDown>,
        #[template_child]
        pub stats_no_merges_check: TemplateChild<gtk4::CheckButton>,
        #[template_child]
        pub stats_no_bots_check: TemplateChild<gtk4::CheckButton>,
        #[template_child]
        pub stats_reset_button: TemplateChild<gtk4::Button>,
        #[template_child]
        pub stats_kpi_commits_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub stats_kpi_contributors_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub stats_kpi_days_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub stats_timeline_title_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub stats_timeline_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub stats_weekday_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub stats_hour_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub stats_contributors_list: TemplateChild<gtk4::ListBox>,

        pub repo_handle: OnceCell<RepoHandle>,
        pub avatar_textures: OnceCell<SharedAvatarCache>,
        pub commits_store: OnceCell<gio::ListStore>,
        pub timeline_chart: OnceCell<StatsBarChart>,
        pub weekday_chart: OnceCell<StatsBarChart>,
        pub hour_chart: OnceCell<StatsBarChart>,
        pub root_path: RefCell<PathBuf>,
        pub repo_name: RefCell<String>,
        pub head_branch: RefCell<Option<String>>,
        pub all_refs: RefCell<Vec<RefInfo>>,
        pub selected_commit_id: RefCell<Option<String>>,
        pub selected_author_email: RefCell<Option<String>>,
        pub row_avatars: RefCell<Vec<glib::WeakRef<adw::Avatar>>>,
        pub stats_entries: RefCell<Vec<StatsCommitEntry>>,
        pub stats_loaded: Cell<bool>,
        pub stats_contributor_emails: RefCell<Vec<Option<String>>>,
        pub updating_stats_controls: Cell<bool>,
        pub working_tree: RefCell<WorkingTreeStatus>,
        pub selected_wt_file: RefCell<Option<(String, bool)>>,
        pub remote_web_url: RefCell<Option<String>>,
        pub active_popover: RefCell<Option<gtk4::Popover>>,
        pub graph_engine: RefCell<GraphLayoutEngine>,
        pub graph_total_lanes: Rc<Cell<usize>>,
        pub loaded_commits_count: Cell<usize>,
        pub has_more_commits: Cell<bool>,
        pub loading_more_commits: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TineRepoView {
        const NAME: &'static str = "TineRepoView";
        type Type = super::TineRepoView;
        type ParentType = gtk4::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TineRepoView {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_navigation();
            obj.setup_working_tree();
            obj.setup_diff_views();
            obj.setup_stats_view();
            obj.setup_commits_list();
            obj.setup_ref_filter();
        }
    }

    impl WidgetImpl for TineRepoView {}
    impl BoxImpl for TineRepoView {}
}

glib::wrapper! {
    pub struct TineRepoView(ObjectSubclass<imp::TineRepoView>)
        @extends gtk4::Box, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Orientable;
}

impl TineRepoView {
    pub fn new(repo_handle: RepoHandle, avatar_textures: SharedAvatarCache) -> Self {
        let view: Self = glib::Object::builder().build();
        let _ = view.imp().repo_handle.set(repo_handle);
        let _ = view.imp().avatar_textures.set(avatar_textures);
        view
    }

    pub fn root_path(&self) -> PathBuf {
        self.imp().root_path.borrow().clone()
    }

    pub fn repo_name(&self) -> String {
        self.imp().repo_name.borrow().clone()
    }

    pub fn subtitle(&self) -> String {
        let imp = self.imp();
        let path = imp.root_path.borrow();
        match imp.head_branch.borrow().as_deref() {
            Some(branch) => format!("{branch} — {}", path.display()),
            None => path.display().to_string(),
        }
    }

    pub fn refresh(&self) {
        let path = self.root_path();
        if !path.as_os_str().is_empty() {
            if let Some(handle) = self.imp().repo_handle.get() {
                handle.refresh(path.clone());
                if self.imp().stats_loaded.get() {
                    handle.load_repo_stats(path);
                }
            }
        }
    }

    pub fn apply_working_tree(&self, status: WorkingTreeStatus) {
        let imp = self.imp();
        let total = status.total_changes();
        let nav_label = if total > 0 {
            format!("Cambios ({total})")
        } else {
            "Cambios".to_string()
        };
        imp.nav_changes_button.set_label(&nav_label);

        imp.wt_staged_header
            .set_label(&format!("Preparados ({})", status.staged.len()));
        imp.wt_unstaged_header
            .set_label(&format!("Sin preparar ({})", status.unstaged.len()));
        imp.wt_unstage_all_button
            .set_sensitive(!status.staged.is_empty());
        imp.wt_stage_all_button
            .set_sensitive(!status.unstaged.is_empty());

        clear_list_box(&imp.wt_staged_list);
        for file in &status.staged {
            let row = self.build_working_file_row(file, true);
            imp.wt_staged_list.append(&row);
        }

        clear_list_box(&imp.wt_unstaged_list);
        for file in &status.unstaged {
            let row = self.build_working_file_row(file, false);
            imp.wt_unstaged_list.append(&row);
        }

        // Keep or clear the diff preview if the previously selected file disappeared.
        let prev_sel = imp.selected_wt_file.borrow().clone();
        let still_exists = prev_sel.as_ref().is_some_and(|(p, staged)| {
            if *staged {
                status.staged.iter().any(|f| f.path == *p)
            } else {
                status.unstaged.iter().any(|f| f.path == *p)
            }
        });
        if !still_exists {
            imp.selected_wt_file.replace(None);
            if let Some(first) = status.unstaged.first() {
                self.select_working_file(first.clone(), false);
            } else if let Some(first) = status.staged.first() {
                self.select_working_file(first.clone(), true);
            } else {
                imp.wt_diff_title_label
                    .set_label("Sin cambios locales pendientes");
                imp.wt_diff_view
                    .buffer()
                    .set_text("El árbol de trabajo está limpio.");
            }
        }

        imp.working_tree.replace(status);
        self.update_commit_button_sensitivity();
    }

    pub fn apply_working_file_diff(&self, file_path: &str, staged: bool, diff: &str) {
        let imp = self.imp();
        let matches_sel = imp
            .selected_wt_file
            .borrow()
            .as_ref()
            .is_some_and(|(p, s)| p == file_path && *s == staged);
        if !matches_sel {
            return;
        }

        let scope = if staged { "Staged" } else { "Unstaged" };
        imp.wt_diff_title_label
            .set_label(&format!("{file_path}  ({scope})"));

        let buf = imp.wt_diff_view.buffer();
        render_unified_diff(&buf, diff);
    }

    pub fn set_remote_web_url(&self, url: Option<String>) {
        self.imp().remote_web_url.replace(url);
    }

    pub fn on_action_completed(&self) {
        let imp = self.imp();
        imp.wt_commit_summary_entry.set_text("");
        imp.wt_commit_body_view.buffer().set_text("");
        imp.wt_amend_check.set_active(false);
        self.update_commit_button_sensitivity();
    }

    pub fn apply_stats_entries(&self, entries: Vec<StatsCommitEntry>) {
        let imp = self.imp();
        imp.stats_loaded.set(true);

        let all_contributors = list_contributors(&entries);
        let mut labels: Vec<String> = Vec::with_capacity(all_contributors.len() + 1);
        let mut emails: Vec<Option<String>> = Vec::with_capacity(all_contributors.len() + 1);
        labels.push("Todos los contribuidores".to_string());
        emails.push(None);
        for c in &all_contributors {
            labels.push(format!("{} ({})", c.name, c.commits));
            emails.push(Some(c.email.clone()));
        }

        let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let model = gtk4::StringList::new(&label_refs);

        imp.updating_stats_controls.set(true);
        imp.stats_contributor_emails.replace(emails);
        imp.stats_contributor_dropdown.set_model(Some(&model));
        imp.stats_contributor_dropdown.set_selected(0);
        imp.updating_stats_controls.set(false);

        imp.stats_entries.replace(entries);
        self.recompute_stats();
    }

    pub fn apply_snapshot(&self, snapshot: RepoSnapshot) {
        let imp = self.imp();
        imp.root_path.replace(snapshot.summary.root_path);
        imp.repo_name.replace(snapshot.summary.name);
        imp.head_branch.replace(snapshot.summary.head_branch);

        let count = snapshot.commits.len();
        imp.loaded_commits_count.set(count);
        imp.has_more_commits.set(snapshot.has_more_commits);
        imp.loading_more_commits.set(false);

        self.update_commits_count_label();
        self.update_load_more_bar();

        imp.all_refs.replace(snapshot.refs);
        self.rebuild_sidebar_refs();

        if let Some(store) = imp.commits_store.get() {
            store.remove_all();
            let mut engine = GraphLayoutEngine::new();
            let graph_rows = engine.push_batch(&snapshot.commits);
            imp.graph_engine.replace(engine);

            let max_lanes = graph_rows.iter().map(|r| r.lane_count).max().unwrap_or(1);
            imp.graph_total_lanes.set(max_lanes);

            let first_commit = snapshot.commits.first().cloned();
            for (commit, graph) in snapshot.commits.into_iter().zip(graph_rows) {
                store.append(&glib::BoxedAnyObject::new(CommitRowData {
                    commit,
                    graph,
                    total_lanes: Rc::clone(&imp.graph_total_lanes),
                }));
            }
            if let Some(commit) = first_commit {
                self.select_commit(commit);
            }
        }
    }

    pub fn append_commits_page(&self, commits: Vec<CommitSummary>, has_more: bool) {
        let imp = self.imp();
        imp.loading_more_commits.set(false);

        if !commits.is_empty() {
            let graph_rows = imp.graph_engine.borrow_mut().push_batch(&commits);
            let old_max = imp.graph_total_lanes.get();
            let new_max = graph_rows.iter().map(|r| r.lane_count).max().unwrap_or(1);
            let grew = new_max > old_max;
            if grew {
                imp.graph_total_lanes.set(new_max);
            }

            if let Some(store) = imp.commits_store.get() {
                let added = commits.len();
                for (commit, graph) in commits.into_iter().zip(graph_rows) {
                    store.append(&glib::BoxedAnyObject::new(CommitRowData {
                        commit,
                        graph,
                        total_lanes: Rc::clone(&imp.graph_total_lanes),
                    }));
                }
                imp.loaded_commits_count
                    .set(imp.loaded_commits_count.get() + added);
            }

            if grew {
                imp.commits_list_view.queue_resize();
            }
        }

        imp.has_more_commits.set(has_more);
        self.update_commits_count_label();
        self.update_load_more_bar();
    }

    pub fn reset_loading_more(&self) {
        self.imp().loading_more_commits.set(false);
        self.update_load_more_bar();
    }

    fn update_commits_count_label(&self) {
        let imp = self.imp();
        let count = imp.loaded_commits_count.get();
        let suffix = if imp.has_more_commits.get() { "+" } else { "" };
        imp.commits_count_label
            .set_label(&format!("All Commits ({count}{suffix})"));
    }

    fn update_load_more_bar(&self) {
        let imp = self.imp();
        let has_more = imp.has_more_commits.get();
        imp.commits_load_more_bar.set_visible(has_more);
        if has_more {
            let count = imp.loaded_commits_count.get();
            imp.commits_load_more_label
                .set_label(&format!("Mostrando {count} commits · baja para cargar más"));
            let loading = imp.loading_more_commits.get();
            imp.commits_load_more_button.set_sensitive(!loading);
            imp.commits_load_more_button.set_label(if loading {
                "Cargando…"
            } else {
                "Cargar +500"
            });
        }
    }

    fn request_load_more_commits(&self) {
        let imp = self.imp();
        if !imp.has_more_commits.get() || imp.loading_more_commits.get() {
            return;
        }
        let path = self.root_path();
        if path.as_os_str().is_empty() {
            return;
        }
        imp.loading_more_commits.set(true);
        self.update_load_more_bar();
        if let Some(handle) = imp.repo_handle.get() {
            handle.load_more_commits(path, imp.loaded_commits_count.get(), DEFAULT_COMMIT_LIMIT);
        }
    }

    pub fn apply_commit_detail(&self, detail: CommitDetail) {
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

        let unified_buf = imp.diff_text_view.buffer();
        let left_buf = imp.diff_left_view.buffer();
        let right_buf = imp.diff_right_view.buffer();
        unified_buf.set_text("");
        left_buf.set_text("");
        right_buf.set_text("");

        if detail.diff.trim().is_empty() {
            let empty_msg = "(Sin diferencias textuales para este commit)";
            unified_buf.set_text(empty_msg);
            left_buf.set_text(empty_msg);
            right_buf.set_text("");
        } else {
            let mut end_iter = unified_buf.end_iter();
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
                    unified_buf.insert_with_tags_by_name(&mut end_iter, line, &[tag]);
                } else {
                    unified_buf.insert(&mut end_iter, line);
                }
            }

            let rows = parse_side_by_side_diff(&detail.diff);
            let mut left_iter = left_buf.end_iter();
            let mut right_iter = right_buf.end_iter();
            for row in &rows {
                append_side_line(&left_buf, &mut left_iter, &row.left);
                append_side_line(&right_buf, &mut right_iter, &row.right);
            }
        }
    }

    pub fn apply_avatar_loaded(&self, email_key: &str, texture: &gdk::Texture) {
        let imp = self.imp();
        if imp.selected_author_email.borrow().as_deref() == Some(email_key) {
            imp.detail_author_avatar.set_custom_image(Some(texture));
        }

        imp.row_avatars.borrow_mut().retain(|weak| {
            let Some(avatar) = weak.upgrade() else {
                return false;
            };
            if avatar.widget_name() == email_key {
                avatar.set_custom_image(Some(texture));
            }
            true
        });
    }

    fn setup_navigation(&self) {
        let imp = self.imp();
        let view_weak = self.downgrade();
        imp.nav_changes_button.connect_toggled(move |btn| {
            if !btn.is_active() {
                return;
            }
            if let Some(view) = view_weak.upgrade() {
                view.imp().main_view_stack.set_visible_child_name("changes");
                let path = view.root_path();
                if !path.as_os_str().is_empty() {
                    if let Some(handle) = view.imp().repo_handle.get() {
                        handle.load_working_tree(path);
                    }
                }
            }
        });

        let view_weak = self.downgrade();
        imp.nav_history_button.connect_toggled(move |btn| {
            if !btn.is_active() {
                return;
            }
            if let Some(view) = view_weak.upgrade() {
                view.imp().main_view_stack.set_visible_child_name("history");
            }
        });

        let view_weak = self.downgrade();
        imp.nav_stats_button.connect_toggled(move |btn| {
            if !btn.is_active() {
                return;
            }
            if let Some(view) = view_weak.upgrade() {
                view.imp().main_view_stack.set_visible_child_name("stats");
                if !view.imp().stats_loaded.get() {
                    let path = view.root_path();
                    if !path.as_os_str().is_empty() {
                        if let Some(handle) = view.imp().repo_handle.get() {
                            handle.load_repo_stats(path);
                        }
                    }
                }
            }
        });
    }

    fn setup_working_tree(&self) {
        let imp = self.imp();
        install_diff_tags(&imp.wt_diff_view.buffer());

        let view_weak = self.downgrade();
        imp.wt_stage_all_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if let Some(handle) = view.imp().repo_handle.get() {
                    handle.stage_all(view.root_path());
                }
            }
        });

        let view_weak = self.downgrade();
        imp.wt_unstage_all_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if let Some(handle) = view.imp().repo_handle.get() {
                    handle.unstage_all(view.root_path());
                }
            }
        });

        let view_weak = self.downgrade();
        imp.wt_commit_summary_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                view.update_commit_button_sensitivity();
            }
        });

        let view_weak = self.downgrade();
        imp.wt_amend_check.connect_toggled(move |_| {
            if let Some(view) = view_weak.upgrade() {
                view.update_commit_button_sensitivity();
            }
        });

        let view_weak = self.downgrade();
        imp.wt_commit_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                view.submit_commit();
            }
        });
    }

    fn update_commit_button_sensitivity(&self) {
        let imp = self.imp();
        let has_summary = !imp.wt_commit_summary_entry.text().trim().is_empty();
        let has_staged = !imp.working_tree.borrow().staged.is_empty();
        let is_amend = imp.wt_amend_check.is_active();
        imp.wt_commit_button
            .set_sensitive(has_summary && (has_staged || is_amend));
    }

    fn submit_commit(&self) {
        let imp = self.imp();
        let summary = imp.wt_commit_summary_entry.text().trim().to_string();
        if summary.is_empty() {
            return;
        }
        let body_buf = imp.wt_commit_body_view.buffer();
        let body = body_buf
            .text(&body_buf.start_iter(), &body_buf.end_iter(), false)
            .trim()
            .to_string();
        let full_msg = if body.is_empty() {
            summary
        } else {
            format!("{summary}\n\n{body}")
        };
        let amend = imp.wt_amend_check.is_active();
        if let Some(handle) = imp.repo_handle.get() {
            handle.create_commit(self.root_path(), full_msg, amend);
        }
    }

    fn select_working_file(&self, file: WorkingFile, staged: bool) {
        let imp = self.imp();
        imp.selected_wt_file
            .replace(Some((file.path.clone(), staged)));
        let scope = if staged { "Staged" } else { "Unstaged" };
        imp.wt_diff_title_label
            .set_label(&format!("{}  ({scope})", file.path));
        imp.wt_diff_view
            .buffer()
            .set_text("Cargando cambios del archivo…");
        if let Some(handle) = imp.repo_handle.get() {
            handle.load_working_file_diff(self.root_path(), file.path, staged, file.is_untracked);
        }
    }

    fn build_working_file_row(&self, file: &WorkingFile, staged: bool) -> gtk4::ListBoxRow {
        let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        row_box.set_margin_top(4);
        row_box.set_margin_bottom(4);
        row_box.set_margin_start(8);
        row_box.set_margin_end(6);

        let badge = gtk4::Label::new(Some(if file.is_untracked {
            "?"
        } else {
            file.status.short_label()
        }));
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
        path_label.add_css_class("caption");

        row_box.append(&badge);
        row_box.append(&path_label);

        let file_for_stage = file.clone();
        let view_weak = self.downgrade();
        let action_btn = gtk4::Button::builder()
            .icon_name(if staged {
                "list-remove-symbolic"
            } else {
                "list-add-symbolic"
            })
            .tooltip_text(if staged {
                "Quitar de preparados (Unstage)"
            } else {
                "Preparar archivo (Stage)"
            })
            .build();
        action_btn.add_css_class("flat");
        action_btn.connect_clicked(move |_| {
            let Some(view) = view_weak.upgrade() else {
                return;
            };
            if let Some(handle) = view.imp().repo_handle.get() {
                if staged {
                    handle.unstage_file(view.root_path(), file_for_stage.path.clone());
                } else {
                    handle.stage_file(view.root_path(), file_for_stage.path.clone());
                }
            }
        });
        row_box.append(&action_btn);

        if !staged {
            let file_for_discard = file.clone();
            let view_weak = self.downgrade();
            let discard_btn = gtk4::Button::builder()
                .icon_name("edit-undo-symbolic")
                .tooltip_text("Descartar cambios")
                .build();
            discard_btn.add_css_class("flat");
            discard_btn.connect_clicked(move |_| {
                let Some(view) = view_weak.upgrade() else {
                    return;
                };
                let target = file_for_discard.clone();
                let view_confirm = view.downgrade();
                let body = if target.is_untracked {
                    format!(
                        "Se eliminará el archivo sin rastrear '{}' de forma permanente.",
                        target.path
                    )
                } else {
                    format!(
                        "Se perderán todos los cambios no guardados en '{}'.",
                        target.path
                    )
                };
                confirm_destructive_dialog(
                    &view,
                    "¿Descartar cambios?",
                    &body,
                    "Descartar",
                    move || {
                        if let Some(v) = view_confirm.upgrade() {
                            if let Some(handle) = v.imp().repo_handle.get() {
                                handle.discard_file(
                                    v.root_path(),
                                    target.path.clone(),
                                    target.is_untracked,
                                );
                            }
                        }
                    },
                );
            });
            row_box.append(&discard_btn);
        }

        let list_row = gtk4::ListBoxRow::new();
        list_row.set_child(Some(&row_box));

        let file_click = file.clone();
        let view_weak = self.downgrade();
        let click = gtk4::GestureClick::new();
        click.connect_released(move |_, _, _, _| {
            if let Some(view) = view_weak.upgrade() {
                view.select_working_file(file_click.clone(), staged);
            }
        });
        list_row.add_controller(click);

        list_row
    }

    fn setup_stats_view(&self) {
        let imp = self.imp();

        let timeline_chart = StatsBarChart::new();
        timeline_chart.set_bar_color(0.28, 0.58, 0.96);
        imp.stats_timeline_host.append(&timeline_chart);
        let _ = imp.timeline_chart.set(timeline_chart);

        let weekday_chart = StatsBarChart::new();
        weekday_chart.set_bar_color(0.26, 0.76, 0.52);
        imp.stats_weekday_host.append(&weekday_chart);
        let _ = imp.weekday_chart.set(weekday_chart);

        let hour_chart = StatsBarChart::new();
        hour_chart.set_bar_color(0.68, 0.45, 0.94);
        imp.stats_hour_host.append(&hour_chart);
        let _ = imp.hour_chart.set(hour_chart);

        let view_weak = self.downgrade();
        imp.stats_date_dropdown.connect_selected_notify(move |dd| {
            if let Some(view) = view_weak.upgrade() {
                let is_custom = dd.selected() == 5;
                view.imp().stats_custom_dates_box.set_visible(is_custom);
                if !view.imp().updating_stats_controls.get() {
                    view.recompute_stats();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.stats_from_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_stats_controls.get() {
                    view.recompute_stats();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.stats_to_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_stats_controls.get() {
                    view.recompute_stats();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.stats_contributor_dropdown
            .connect_selected_notify(move |_| {
                if let Some(view) = view_weak.upgrade() {
                    if !view.imp().updating_stats_controls.get() {
                        view.recompute_stats();
                    }
                }
            });

        let view_weak = self.downgrade();
        imp.stats_no_merges_check.connect_toggled(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_stats_controls.get() {
                    view.recompute_stats();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.stats_no_bots_check.connect_toggled(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_stats_controls.get() {
                    view.recompute_stats();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.stats_reset_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                let imp = view.imp();
                imp.updating_stats_controls.set(true);
                imp.stats_date_dropdown.set_selected(0);
                imp.stats_custom_dates_box.set_visible(false);
                imp.stats_from_entry.set_text("");
                imp.stats_to_entry.set_text("");
                imp.stats_contributor_dropdown.set_selected(0);
                imp.stats_no_merges_check.set_active(false);
                imp.stats_no_bots_check.set_active(false);
                imp.updating_stats_controls.set(false);
                view.recompute_stats();
            }
        });
    }

    fn current_stats_filter(&self) -> StatsFilter {
        let imp = self.imp();
        let preset = match imp.stats_date_dropdown.selected() {
            1 => DateRangePreset::Last7Days,
            2 => DateRangePreset::Last30Days,
            3 => DateRangePreset::Last90Days,
            4 => DateRangePreset::LastYear,
            5 => DateRangePreset::Custom,
            _ => DateRangePreset::AllTime,
        };

        let from_text = imp.stats_from_entry.text().trim().to_string();
        let to_text = imp.stats_to_entry.text().trim().to_string();
        let contributor_idx = imp.stats_contributor_dropdown.selected() as usize;
        let contributor_email = imp
            .stats_contributor_emails
            .borrow()
            .get(contributor_idx)
            .cloned()
            .flatten();

        StatsFilter {
            preset,
            from_date: (!from_text.is_empty()).then_some(from_text),
            to_date: (!to_text.is_empty()).then_some(to_text),
            contributor_email,
            exclude_merges: imp.stats_no_merges_check.is_active(),
            exclude_bots: imp.stats_no_bots_check.is_active(),
        }
    }

    fn recompute_stats(&self) {
        let imp = self.imp();
        let filter = self.current_stats_filter();
        let now = AppState::now_unix() as i64;
        let report = compute_repo_stats(&imp.stats_entries.borrow(), &filter, now);

        imp.stats_kpi_commits_label
            .set_label(&report.total_commits.to_string());
        imp.stats_kpi_contributors_label
            .set_label(&report.active_contributors.to_string());
        imp.stats_kpi_days_label
            .set_label(&report.active_days.to_string());

        imp.stats_timeline_title_label
            .set_label(&report.timeline_title);
        if let Some(chart) = imp.timeline_chart.get() {
            chart.set_buckets(report.timeline);
        }
        if let Some(chart) = imp.weekday_chart.get() {
            chart.set_buckets(report.by_weekday);
        }
        if let Some(chart) = imp.hour_chart.get() {
            chart.set_buckets(report.by_hour);
        }

        clear_list_box(&imp.stats_contributors_list);
        for c in report.contributors.into_iter().take(50) {
            let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            row_box.set_margin_top(8);
            row_box.set_margin_bottom(8);
            row_box.set_margin_start(12);
            row_box.set_margin_end(12);

            let avatar = adw::Avatar::new(28, Some(&c.name), true);
            let custom_tex = imp
                .avatar_textures
                .get()
                .and_then(|cache| cache.borrow().get(&c.email).cloned());
            avatar.set_custom_image(custom_tex.as_ref());

            let info_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            info_box.set_hexpand(true);

            let name_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let name_label = gtk4::Label::builder()
                .label(&c.name)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            name_label.add_css_class("heading");

            let pct = f64::from(c.share_permille) / 10.0;
            let count_label = gtk4::Label::builder()
                .label(format!("{} commits ({pct:.1}%)", c.commits))
                .xalign(1.0)
                .build();
            count_label.add_css_class("caption");
            count_label.add_css_class("dim-label");

            name_row.append(&name_label);
            name_row.append(&count_label);

            let progress = gtk4::ProgressBar::new();
            progress.set_fraction(f64::from(c.share_permille) / 1000.0);
            progress.add_css_class("stats-progress");

            info_box.append(&name_row);
            info_box.append(&progress);

            row_box.append(&avatar);
            row_box.append(&info_box);

            let list_row = gtk4::ListBoxRow::new();
            list_row.set_child(Some(&row_box));
            list_row.set_activatable(true);

            let email_target = c.email.clone();
            let view_weak = self.downgrade();
            let click = gtk4::GestureClick::new();
            click.connect_released(move |_, _, _, _| {
                let Some(view) = view_weak.upgrade() else {
                    return;
                };
                let imp = view.imp();
                let current_idx = imp.stats_contributor_dropdown.selected() as usize;
                let target_idx = imp
                    .stats_contributor_emails
                    .borrow()
                    .iter()
                    .position(|opt| opt.as_deref() == Some(email_target.as_str()));

                if let Some(idx) = target_idx {
                    if current_idx == idx {
                        imp.stats_contributor_dropdown.set_selected(0);
                    } else {
                        imp.stats_contributor_dropdown.set_selected(idx as u32);
                    }
                }
            });
            list_row.add_controller(click);

            imp.stats_contributors_list.append(&list_row);
        }
    }

    fn setup_diff_views(&self) {
        let imp = self.imp();
        install_diff_tags(&imp.diff_text_view.buffer());
        install_diff_tags(&imp.diff_left_view.buffer());
        install_diff_tags(&imp.diff_right_view.buffer());

        // Synchronize vertical scrolling between left and right split-diff panes.
        let syncing = Rc::new(Cell::new(false));
        let left_vadj = imp.diff_left_scroll.vadjustment();
        let right_vadj = imp.diff_right_scroll.vadjustment();

        {
            let right_vadj = right_vadj.clone();
            let syncing = Rc::clone(&syncing);
            left_vadj.connect_value_changed(move |adj| {
                if syncing.get() {
                    return;
                }
                syncing.set(true);
                right_vadj.set_value(adj.value());
                syncing.set(false);
            });
        }
        {
            let left_vadj = left_vadj.clone();
            let syncing = Rc::clone(&syncing);
            right_vadj.connect_value_changed(move |adj| {
                if syncing.get() {
                    return;
                }
                syncing.set(true);
                left_vadj.set_value(adj.value());
                syncing.set(false);
            });
        }

        // Show Paralelo/Unificado toggle only when on the Changes tab.
        let view_weak = self.downgrade();
        imp.inspector_stack
            .connect_visible_child_name_notify(move |stack| {
                if let Some(view) = view_weak.upgrade() {
                    let is_changes = stack.visible_child_name().as_deref() == Some("changes");
                    view.imp().diff_mode_box.set_visible(is_changes);
                }
            });

        let view_weak = self.downgrade();
        imp.diff_split_button.connect_toggled(move |btn| {
            if let Some(view) = view_weak.upgrade() {
                let page = if btn.is_active() { "split" } else { "unified" };
                view.imp().diff_mode_stack.set_visible_child_name(page);
            }
        });
    }

    fn setup_commits_list(&self) {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk4::SingleSelection::new(Some(store.clone()));

        let factory = gtk4::SignalListItemFactory::new();
        let view_weak_setup = self.downgrade();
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
            if let Some(view) = view_weak_setup.upgrade() {
                view.imp().row_avatars.borrow_mut().push(avatar.downgrade());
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

            let right_click = gtk4::GestureClick::builder().button(3).build();
            let item_weak = item.downgrade();
            let row_weak = row.downgrade();
            let view_weak_ctx = view_weak_setup.clone();
            right_click.connect_pressed(move |_, _, x, y| {
                let (Some(view), Some(item), Some(row)) = (
                    view_weak_ctx.upgrade(),
                    item_weak.upgrade(),
                    row_weak.upgrade(),
                ) else {
                    return;
                };
                let Some(boxed) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                    return;
                };
                let commit = boxed.borrow::<CommitRowData>().commit.clone();
                view.show_commit_context_menu(&row, x, y, commit);
            });
            row.add_controller(right_click);

            item.set_child(Some(&row));
        });

        let view_weak_bind = self.downgrade();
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
            graph.set_layout(row_data.graph.clone(), row_data.total_lanes.get());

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
                let custom_tex = view_weak_bind.upgrade().and_then(|view| {
                    view.imp()
                        .avatar_textures
                        .get()
                        .and_then(|cache| cache.borrow().get(&email_key).cloned())
                });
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

        let view_weak = self.downgrade();
        selection.connect_selected_item_notify(move |sel| {
            let Some(view) = view_weak.upgrade() else {
                return;
            };
            let Some(boxed) = sel.selected_item().and_downcast::<glib::BoxedAnyObject>() else {
                return;
            };
            let commit = boxed.borrow::<CommitRowData>().commit.clone();
            view.select_commit(commit);
        });

        let imp = self.imp();
        imp.commits_list_view.set_model(Some(&selection));
        imp.commits_list_view.set_factory(Some(&factory));
        let _ = imp.commits_store.set(store);

        let view_weak = self.downgrade();
        imp.commits_scroll
            .vadjustment()
            .connect_value_changed(move |adj| {
                if adj.upper() > adj.page_size()
                    && adj.value() + adj.page_size() >= adj.upper() - 240.0
                {
                    if let Some(view) = view_weak.upgrade() {
                        view.request_load_more_commits();
                    }
                }
            });

        let view_weak = self.downgrade();
        imp.commits_load_more_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                view.request_load_more_commits();
            }
        });
    }

    fn setup_ref_filter(&self) {
        let view_weak = self.downgrade();
        self.imp()
            .ref_filter_entry
            .connect_search_changed(move |_| {
                if let Some(view) = view_weak.upgrade() {
                    view.rebuild_sidebar_refs();
                }
            });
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
                RefKind::LocalBranch => {
                    let row = gtk4::ListBoxRow::new();
                    row.set_child(Some(&label));
                    let branch_name = r.name.clone();
                    let is_head = r.is_head;
                    let view_weak = self.downgrade();
                    let row_weak = row.downgrade();
                    let right_click = gtk4::GestureClick::builder().button(3).build();
                    right_click.connect_pressed(move |_, _, x, y| {
                        if let (Some(view), Some(row)) = (view_weak.upgrade(), row_weak.upgrade()) {
                            view.show_branch_context_menu(&row, x, y, &branch_name, is_head);
                        }
                    });
                    row.add_controller(right_click);
                    imp.branches_list.append(&row);
                }
                RefKind::RemoteBranch => imp.remotes_list.append(&label),
                RefKind::Tag => imp.tags_list.append(&label),
            }
        }
    }

    fn show_commit_context_menu(
        &self,
        anchor: &impl IsA<gtk4::Widget>,
        x: f64,
        y: f64,
        commit: CommitSummary,
    ) {
        if let Some(prev) = self.imp().active_popover.borrow_mut().take() {
            prev.popdown();
            prev.unparent();
        }

        let popover = gtk4::Popover::new();
        popover.set_has_arrow(false);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.set_parent(anchor);

        let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        menu.set_margin_top(6);
        menu.set_margin_bottom(6);
        menu.set_margin_start(6);
        menu.set_margin_end(6);

        // 1. Ver cambios
        {
            let commit_c = commit.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button("Ver cambios (Changes)");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                if let Some(view) = view_weak.upgrade() {
                    view.select_commit(commit_c.clone());
                    view.imp().inspector_stack.set_visible_child_name("changes");
                }
            });
            menu.append(&btn);
        }

        // 2. Abrir en GitHub / GitLab (if remote URL is known)
        if let Some(base_url) = self.imp().remote_web_url.borrow().clone() {
            let commit_url = format!("{base_url}/commit/{}", commit.id);
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button("Abrir en navegador (GitHub / GitLab)");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                if let Some(view) = view_weak.upgrade() {
                    let parent_win = view.root().and_then(|r| r.downcast::<gtk4::Window>().ok());
                    #[allow(deprecated)]
                    gtk4::show_uri(parent_win.as_ref(), &commit_url, gdk::CURRENT_TIME);
                }
            });
            menu.append(&btn);
        }

        menu.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

        // 3. Checkout local branches attached to this commit + Detached HEAD
        let local_branches: Vec<RefInfo> = commit
            .refs
            .iter()
            .filter(|r| r.kind == RefKind::LocalBranch)
            .cloned()
            .collect();

        for branch in &local_branches {
            if branch.is_head {
                continue;
            }
            let branch_name = branch.name.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button(&format!("Checkout '{}'", branch_name));
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                if let Some(view) = view_weak.upgrade() {
                    if let Some(handle) = view.imp().repo_handle.get() {
                        handle.checkout(view.root_path(), branch_name.clone());
                    }
                }
            });
            menu.append(&btn);
        }

        {
            let sha = commit.id.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button("Checkout (Detached HEAD)");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                if let Some(view) = view_weak.upgrade() {
                    if let Some(handle) = view.imp().repo_handle.get() {
                        handle.checkout(view.root_path(), sha.clone());
                    }
                }
            });
            menu.append(&btn);
        }

        menu.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

        // 4. Create Branch / Delete Branch / Create Tag / Cherry-pick
        {
            let sha = commit.id.clone();
            let short = commit.short_id.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button("Crear rama desde aquí…");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                let Some(view) = view_weak.upgrade() else {
                    return;
                };
                let sha_c = sha.clone();
                let view_inner = view.downgrade();
                prompt_text_dialog(
                    &view,
                    "Crear nueva rama",
                    &format!("Se creará y activará una nueva rama desde {short}."),
                    "nombre-de-la-rama",
                    "Crear rama",
                    move |name| {
                        if let Some(v) = view_inner.upgrade() {
                            if let Some(handle) = v.imp().repo_handle.get() {
                                handle.create_branch(v.root_path(), name, sha_c.clone());
                            }
                        }
                    },
                );
            });
            menu.append(&btn);
        }

        for branch in &local_branches {
            if branch.is_head {
                continue;
            }
            let branch_name = branch.name.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button(&format!("Eliminar rama '{}'", branch_name));
            btn.add_css_class("destructive-action");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                let Some(view) = view_weak.upgrade() else {
                    return;
                };
                let name_c = branch_name.clone();
                let view_inner = view.downgrade();
                confirm_destructive_dialog(
                    &view,
                    "¿Eliminar rama?",
                    &format!("Se eliminará la rama local '{name_c}' (git branch -d)."),
                    "Eliminar",
                    move || {
                        if let Some(v) = view_inner.upgrade() {
                            if let Some(handle) = v.imp().repo_handle.get() {
                                handle.delete_branch(v.root_path(), name_c.clone());
                            }
                        }
                    },
                );
            });
            menu.append(&btn);
        }

        {
            let sha = commit.id.clone();
            let short = commit.short_id.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button("Crear tag…");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                let Some(view) = view_weak.upgrade() else {
                    return;
                };
                let sha_c = sha.clone();
                let view_inner = view.downgrade();
                prompt_text_dialog(
                    &view,
                    "Crear nuevo tag",
                    &format!("Se creará un tag apuntando al commit {short}."),
                    "v1.0.0",
                    "Crear tag",
                    move |name| {
                        if let Some(v) = view_inner.upgrade() {
                            if let Some(handle) = v.imp().repo_handle.get() {
                                handle.create_tag(v.root_path(), name, sha_c.clone());
                            }
                        }
                    },
                );
            });
            menu.append(&btn);
        }

        {
            let sha = commit.id.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button("Cherry-pick");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                if let Some(view) = view_weak.upgrade() {
                    if let Some(handle) = view.imp().repo_handle.get() {
                        handle.cherry_pick(view.root_path(), sha.clone());
                    }
                }
            });
            menu.append(&btn);
        }

        menu.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

        // 5. Copy SHA / Copy Message
        {
            let sha = commit.id.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button("Copiar SHA del commit");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                if let Some(view) = view_weak.upgrade() {
                    view.display().clipboard().set_text(&sha);
                }
            });
            menu.append(&btn);
        }

        {
            let msg = commit.summary.clone();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button("Copiar mensaje del commit");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                if let Some(view) = view_weak.upgrade() {
                    view.display().clipboard().set_text(&msg);
                }
            });
            menu.append(&btn);
        }

        popover.set_child(Some(&menu));
        let view_weak = self.downgrade();
        popover.connect_closed(move |p| {
            p.unparent();
            if let Some(view) = view_weak.upgrade() {
                view.imp().active_popover.borrow_mut().take();
            }
        });
        popover.popup();
        self.imp().active_popover.replace(Some(popover));
    }

    fn show_branch_context_menu(
        &self,
        anchor: &impl IsA<gtk4::Widget>,
        x: f64,
        y: f64,
        branch_name: &str,
        is_head: bool,
    ) {
        if let Some(prev) = self.imp().active_popover.borrow_mut().take() {
            prev.popdown();
            prev.unparent();
        }

        let popover = gtk4::Popover::new();
        popover.set_has_arrow(false);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.set_parent(anchor);

        let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        menu.set_margin_top(6);
        menu.set_margin_bottom(6);
        menu.set_margin_start(6);
        menu.set_margin_end(6);

        if !is_head {
            let target = branch_name.to_string();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button(&format!("Checkout '{target}'"));
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                if let Some(view) = view_weak.upgrade() {
                    if let Some(handle) = view.imp().repo_handle.get() {
                        handle.checkout(view.root_path(), target.clone());
                    }
                }
            });
            menu.append(&btn);
        }

        {
            let start = branch_name.to_string();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button(&format!("Crear rama desde '{start}'…"));
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                let Some(view) = view_weak.upgrade() else {
                    return;
                };
                let start_c = start.clone();
                let view_inner = view.downgrade();
                prompt_text_dialog(
                    &view,
                    "Crear nueva rama",
                    &format!("Se creará y activará una rama desde '{start_c}'."),
                    "nombre-de-la-rama",
                    "Crear rama",
                    move |name| {
                        if let Some(v) = view_inner.upgrade() {
                            if let Some(handle) = v.imp().repo_handle.get() {
                                handle.create_branch(v.root_path(), name, start_c.clone());
                            }
                        }
                    },
                );
            });
            menu.append(&btn);
        }

        if !is_head {
            let target = branch_name.to_string();
            let view_weak = self.downgrade();
            let pop_weak = popover.downgrade();
            let btn = make_menu_button(&format!("Eliminar rama '{target}'"));
            btn.add_css_class("destructive-action");
            btn.connect_clicked(move |_| {
                if let Some(p) = pop_weak.upgrade() {
                    p.popdown();
                }
                let Some(view) = view_weak.upgrade() else {
                    return;
                };
                let name_c = target.clone();
                let view_inner = view.downgrade();
                confirm_destructive_dialog(
                    &view,
                    "¿Eliminar rama?",
                    &format!("Se eliminará la rama local '{name_c}' (git branch -d)."),
                    "Eliminar",
                    move || {
                        if let Some(v) = view_inner.upgrade() {
                            if let Some(handle) = v.imp().repo_handle.get() {
                                handle.delete_branch(v.root_path(), name_c.clone());
                            }
                        }
                    },
                );
            });
            menu.append(&btn);
        }

        popover.set_child(Some(&menu));
        let view_weak = self.downgrade();
        popover.connect_closed(move |p| {
            p.unparent();
            if let Some(view) = view_weak.upgrade() {
                view.imp().active_popover.borrow_mut().take();
            }
        });
        popover.popup();
        self.imp().active_popover.replace(Some(popover));
    }

    fn select_commit(&self, commit: CommitSummary) {
        let imp = self.imp();
        let email_key = commit.author_email.trim().to_lowercase();
        imp.selected_commit_id.replace(Some(commit.id.clone()));
        imp.selected_author_email.replace(Some(email_key.clone()));

        imp.detail_summary_label.set_label(&commit.summary);
        imp.detail_author_avatar.set_text(Some(&commit.author_name));
        let custom_tex = imp
            .avatar_textures
            .get()
            .and_then(|cache| cache.borrow().get(&email_key).cloned());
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
        let body_trimmed = commit.body.trim();
        let has_body = !body_trimmed.is_empty() && body_trimmed != commit.summary.trim();
        imp.detail_body_label.set_visible(has_body);
        imp.detail_body_label.set_label(body_trimmed);

        clear_list_box(&imp.changed_files_list);
        let loading_msg = "Cargando cambios del commit…";
        imp.diff_text_view.buffer().set_text(loading_msg);
        imp.diff_left_view.buffer().set_text(loading_msg);
        imp.diff_right_view.buffer().set_text("");

        let root_path = self.root_path();
        if let Some(handle) = imp.repo_handle.get() {
            handle.load_commit_detail(root_path, commit.id);
        }
    }
}

pub fn clear_list_box(list: &gtk4::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

fn install_diff_tags(buffer: &gtk4::TextBuffer) {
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
    let empty_tag = gtk4::TextTag::builder()
        .name("diff-empty")
        .paragraph_background_rgba(&gdk::RGBA::new(0.5, 0.5, 0.5, 0.08))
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
    let lineno_tag = gtk4::TextTag::builder()
        .name("diff-lineno")
        .foreground_rgba(&gdk::RGBA::new(0.6, 0.6, 0.65, 0.7))
        .build();

    tag_table.add(&add_tag);
    tag_table.add(&del_tag);
    tag_table.add(&empty_tag);
    tag_table.add(&hunk_tag);
    tag_table.add(&header_tag);
    tag_table.add(&lineno_tag);
}

fn append_side_line(buffer: &gtk4::TextBuffer, iter: &mut gtk4::TextIter, side: &DiffSideLine) {
    let line_tag = match side.kind {
        DiffLineKind::Added => Some("diff-add"),
        DiffLineKind::Deleted => Some("diff-del"),
        DiffLineKind::Empty => Some("diff-empty"),
        DiffLineKind::Hunk => Some("diff-hunk"),
        DiffLineKind::Header => Some("diff-header"),
        DiffLineKind::Context => None,
    };

    let prefix = match side.line_no {
        Some(no) => format!("{no:>4} │ "),
        None => "     │ ".to_string(),
    };

    if let Some(tag) = line_tag {
        buffer.insert_with_tags_by_name(iter, &prefix, &["diff-lineno", tag]);
        buffer.insert_with_tags_by_name(iter, &side.text, &[tag]);
        buffer.insert_with_tags_by_name(iter, "\n", &[tag]);
    } else {
        buffer.insert_with_tags_by_name(iter, &prefix, &["diff-lineno"]);
        buffer.insert(iter, &side.text);
        buffer.insert(iter, "\n");
    }
}

fn render_unified_diff(buffer: &gtk4::TextBuffer, diff: &str) {
    buffer.set_text("");
    if diff.trim().is_empty() {
        buffer.set_text("(Sin diferencias textuales para este archivo)");
        return;
    }
    let mut end_iter = buffer.end_iter();
    for line in diff.split_inclusive('\n') {
        let tag_name = if line.starts_with("diff --git")
            || line.starts_with("index ")
            || line.starts_with("--- ")
            || line.starts_with("+++ ")
            || line.starts_with("new file mode")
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

fn make_menu_button(label: &str) -> gtk4::Button {
    let lbl = gtk4::Label::builder().label(label).xalign(0.0).build();
    let btn = gtk4::Button::builder().child(&lbl).build();
    btn.add_css_class("flat");
    btn
}

#[allow(deprecated)]
fn prompt_text_dialog<F>(
    parent: &impl IsA<gtk4::Widget>,
    heading: &str,
    body: &str,
    placeholder: &str,
    confirm_label: &str,
    on_confirm: F,
) where
    F: Fn(String) + 'static,
{
    let parent_win = parent
        .root()
        .and_then(|r| r.downcast::<gtk4::Window>().ok());
    let dialog = adw::MessageDialog::builder()
        .heading(heading)
        .body(body)
        .modal(true)
        .build();
    if let Some(ref win) = parent_win {
        dialog.set_transient_for(Some(win));
    }

    let entry = gtk4::Entry::builder()
        .placeholder_text(placeholder)
        .activates_default(true)
        .build();
    dialog.set_extra_child(Some(&entry));

    dialog.add_response("cancel", "Cancelar");
    dialog.add_response("ok", confirm_label);
    dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("ok"));
    dialog.set_close_response("cancel");

    let entry_clone = entry.clone();
    dialog.connect_response(None, move |dlg, resp| {
        if resp == "ok" {
            let value = entry_clone.text().trim().to_string();
            if !value.is_empty() {
                on_confirm(value);
            }
        }
        dlg.close();
    });

    dialog.present();
    entry.grab_focus();
}

#[allow(deprecated)]
fn confirm_destructive_dialog<F>(
    parent: &impl IsA<gtk4::Widget>,
    heading: &str,
    body: &str,
    confirm_label: &str,
    on_confirm: F,
) where
    F: Fn() + 'static,
{
    let parent_win = parent
        .root()
        .and_then(|r| r.downcast::<gtk4::Window>().ok());
    let dialog = adw::MessageDialog::builder()
        .heading(heading)
        .body(body)
        .modal(true)
        .build();
    if let Some(ref win) = parent_win {
        dialog.set_transient_for(Some(win));
    }

    dialog.add_response("cancel", "Cancelar");
    dialog.add_response("confirm", confirm_label);
    dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    dialog.connect_response(None, move |dlg, resp| {
        if resp == "confirm" {
            on_confirm();
        }
        dlg.close();
    });

    dialog.present();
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
