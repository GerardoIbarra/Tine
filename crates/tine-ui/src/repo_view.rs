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
use tine_core::{
    compute_graph_layout, compute_repo_stats, list_contributors, parse_side_by_side_diff, AppState,
    CommitDetail, CommitSummary, DateRangePreset, DiffLineKind, DiffSideLine, FileChangeStatus,
    GraphRowLayout, RefInfo, RefKind, RepoHandle, RepoSnapshot, StatsCommitEntry, StatsFilter,
};

use crate::graph_cell::GraphCell;
use crate::stats_chart::StatsBarChart;

pub type SharedAvatarCache = Rc<RefCell<HashMap<String, gdk::Texture>>>;

#[derive(Clone)]
struct CommitRowData {
    commit: CommitSummary,
    graph: GraphRowLayout,
    total_lanes: usize,
}

mod imp {
    use super::*;

    #[derive(Default, gtk4::CompositeTemplate)]
    #[template(resource = "/io/github/gerardoibarra/Tine/ui/repo_view.ui")]
    pub struct TineRepoView {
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

        imp.commits_count_label
            .set_label(&format!("All Commits ({})", snapshot.commits.len()));

        imp.all_refs.replace(snapshot.refs);
        self.rebuild_sidebar_refs();

        if let Some(store) = imp.commits_store.get() {
            store.remove_all();
            let graph_rows = compute_graph_layout(&snapshot.commits);
            let total_lanes = graph_rows.iter().map(|r| r.lane_count).max().unwrap_or(1);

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
                RefKind::LocalBranch => imp.branches_list.append(&label),
                RefKind::RemoteBranch => imp.remotes_list.append(&label),
                RefKind::Tag => imp.tags_list.append(&label),
            }
        }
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
