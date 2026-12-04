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
    compute_graph_layout, parse_side_by_side_diff, AppState, CommitDetail, CommitSummary,
    DiffLineKind, DiffSideLine, FileChangeStatus, GraphRowLayout, RefInfo, RefKind, RepoHandle,
    RepoSnapshot,
};

use crate::graph_cell::GraphCell;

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

        pub repo_handle: OnceCell<RepoHandle>,
        pub avatar_textures: OnceCell<SharedAvatarCache>,
        pub commits_store: OnceCell<gio::ListStore>,
        pub root_path: RefCell<PathBuf>,
        pub repo_name: RefCell<String>,
        pub head_branch: RefCell<Option<String>>,
        pub all_refs: RefCell<Vec<RefInfo>>,
        pub selected_commit_id: RefCell<Option<String>>,
        pub selected_author_email: RefCell<Option<String>>,
        pub row_avatars: RefCell<Vec<glib::WeakRef<adw::Avatar>>>,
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
            obj.setup_diff_views();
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
                handle.refresh(path);
            }
        }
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
        let has_body = !commit.body.trim().is_empty();
        imp.detail_body_label.set_visible(has_body);
        imp.detail_body_label.set_label(&commit.body);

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
