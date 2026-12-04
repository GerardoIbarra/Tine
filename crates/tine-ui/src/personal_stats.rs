use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;

use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use tine_core::{
    compute_personal_stats, AppState, DateRangePreset, RepoHandle, StatsCommitEntry, StatsFilter,
};

use crate::repo_view::clear_list_box;
use crate::stats_chart::StatsBarChart;

type RepoEntries = (String, PathBuf, Vec<StatsCommitEntry>);

mod imp {
    use super::*;

    #[derive(Default, gtk4::CompositeTemplate)]
    #[template(resource = "/io/github/gerardoibarra/Tine/ui/personal_stats.ui")]
    pub struct TinePersonalStatsView {
        #[template_child]
        pub date_dropdown: TemplateChild<gtk4::DropDown>,
        #[template_child]
        pub custom_dates_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub from_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub to_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub identity_entry: TemplateChild<gtk4::Entry>,
        #[template_child]
        pub no_merges_check: TemplateChild<gtk4::CheckButton>,
        #[template_child]
        pub repos_scanned_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub reset_button: TemplateChild<gtk4::Button>,

        #[template_child]
        pub kpi_commits_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub kpi_repos_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub kpi_days_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub kpi_streak_label: TemplateChild<gtk4::Label>,

        #[template_child]
        pub timeline_title_label: TemplateChild<gtk4::Label>,
        #[template_child]
        pub timeline_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub weekday_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub hour_host: TemplateChild<gtk4::Box>,
        #[template_child]
        pub repos_list: TemplateChild<gtk4::ListBox>,

        pub repo_handle: OnceCell<RepoHandle>,
        pub timeline_chart: OnceCell<StatsBarChart>,
        pub weekday_chart: OnceCell<StatsBarChart>,
        pub hour_chart: OnceCell<StatsBarChart>,
        pub repos_data: RefCell<Vec<RepoEntries>>,
        pub default_identity: RefCell<String>,
        pub updating_controls: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TinePersonalStatsView {
        const NAME: &'static str = "TinePersonalStatsView";
        type Type = super::TinePersonalStatsView;
        type ParentType = gtk4::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TinePersonalStatsView {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup_controls();
        }
    }

    impl WidgetImpl for TinePersonalStatsView {}
    impl BoxImpl for TinePersonalStatsView {}
}

glib::wrapper! {
    pub struct TinePersonalStatsView(ObjectSubclass<imp::TinePersonalStatsView>)
        @extends gtk4::Box, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Orientable;
}

impl TinePersonalStatsView {
    pub fn new(repo_handle: RepoHandle) -> Self {
        let view: Self = glib::Object::builder().build();
        let _ = view.imp().repo_handle.set(repo_handle);
        view
    }

    pub fn apply_data(&self, default_identity: Vec<String>, repos: Vec<RepoEntries>) {
        let imp = self.imp();
        let joined = default_identity.join(", ");
        imp.default_identity.replace(joined.clone());

        if imp.identity_entry.text().trim().is_empty() && !joined.is_empty() {
            imp.updating_controls.set(true);
            imp.identity_entry.set_text(&joined);
            imp.updating_controls.set(false);
        }

        let repo_count = repos.len();
        imp.repos_scanned_label.set_label(&format!(
            "{repo_count} {} analizados",
            if repo_count == 1 {
                "repositorio"
            } else {
                "repositorios"
            }
        ));
        imp.repos_data.replace(repos);
        self.recompute();
    }

    fn setup_controls(&self) {
        let imp = self.imp();

        let timeline_chart = StatsBarChart::new();
        timeline_chart.set_bar_color(0.28, 0.58, 0.96);
        imp.timeline_host.append(&timeline_chart);
        let _ = imp.timeline_chart.set(timeline_chart);

        let weekday_chart = StatsBarChart::new();
        weekday_chart.set_bar_color(0.26, 0.76, 0.52);
        imp.weekday_host.append(&weekday_chart);
        let _ = imp.weekday_chart.set(weekday_chart);

        let hour_chart = StatsBarChart::new();
        hour_chart.set_bar_color(0.95, 0.56, 0.24);
        imp.hour_host.append(&hour_chart);
        let _ = imp.hour_chart.set(hour_chart);

        // Default to Last 30 Days for a snappy personal overview.
        imp.updating_controls.set(true);
        imp.date_dropdown.set_selected(2);
        imp.updating_controls.set(false);

        let view_weak = self.downgrade();
        imp.date_dropdown.connect_selected_notify(move |dd| {
            if let Some(view) = view_weak.upgrade() {
                view.imp().custom_dates_box.set_visible(dd.selected() == 5);
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.from_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.to_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.identity_entry.connect_changed(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.no_merges_check.connect_toggled(move |_| {
            if let Some(view) = view_weak.upgrade() {
                if !view.imp().updating_controls.get() {
                    view.recompute();
                }
            }
        });

        let view_weak = self.downgrade();
        imp.reset_button.connect_clicked(move |_| {
            if let Some(view) = view_weak.upgrade() {
                let imp = view.imp();
                imp.updating_controls.set(true);
                imp.date_dropdown.set_selected(2);
                imp.custom_dates_box.set_visible(false);
                imp.from_entry.set_text("");
                imp.to_entry.set_text("");
                imp.identity_entry.set_text(&imp.default_identity.borrow());
                imp.no_merges_check.set_active(true);
                imp.updating_controls.set(false);
                view.recompute();
            }
        });
    }

    fn recompute(&self) {
        let imp = self.imp();
        let preset = match imp.date_dropdown.selected() {
            1 => DateRangePreset::Last7Days,
            2 => DateRangePreset::Last30Days,
            3 => DateRangePreset::Last90Days,
            4 => DateRangePreset::LastYear,
            5 => DateRangePreset::Custom,
            _ => DateRangePreset::AllTime,
        };

        let from_text = imp.from_entry.text().trim().to_string();
        let to_text = imp.to_entry.text().trim().to_string();
        let filter = StatsFilter {
            preset,
            from_date: (!from_text.is_empty()).then_some(from_text),
            to_date: (!to_text.is_empty()).then_some(to_text),
            contributor_email: None,
            exclude_merges: imp.no_merges_check.is_active(),
            exclude_bots: true,
        };

        let identity_terms: Vec<String> = imp
            .identity_entry
            .text()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let now = AppState::now_unix() as i64;
        let report =
            compute_personal_stats(&imp.repos_data.borrow(), &identity_terms, &filter, now);

        imp.kpi_commits_label
            .set_label(&report.total_commits.to_string());
        imp.kpi_repos_label
            .set_label(&report.active_repos.to_string());
        imp.kpi_days_label
            .set_label(&report.active_days.to_string());
        imp.kpi_streak_label.set_label(&format!(
            "{} d / {} d",
            report.current_streak_days, report.longest_streak_days
        ));

        imp.timeline_title_label.set_label(&report.timeline_title);
        if let Some(chart) = imp.timeline_chart.get() {
            chart.set_buckets(report.timeline);
        }
        if let Some(chart) = imp.weekday_chart.get() {
            chart.set_buckets(report.by_weekday);
        }
        if let Some(chart) = imp.hour_chart.get() {
            chart.set_buckets(report.by_hour);
        }

        clear_list_box(&imp.repos_list);
        for item in report.by_repo {
            let row_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            row_box.set_margin_top(8);
            row_box.set_margin_bottom(8);
            row_box.set_margin_start(12);
            row_box.set_margin_end(12);

            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let name_lbl = gtk4::Label::builder()
                .label(&item.repo_name)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            name_lbl.add_css_class("heading");

            let pct = f64::from(item.share_permille) / 10.0;
            let count_lbl = gtk4::Label::builder()
                .label(format!("{} commits ({pct:.1}%)", item.commits))
                .xalign(1.0)
                .build();
            count_lbl.add_css_class("caption");
            count_lbl.add_css_class("dim-label");

            top.append(&name_lbl);
            top.append(&count_lbl);

            let progress = gtk4::ProgressBar::new();
            progress.set_fraction(f64::from(item.share_permille) / 1000.0);
            progress.add_css_class("stats-progress");

            row_box.append(&top);
            row_box.append(&progress);

            let list_row = gtk4::ListBoxRow::new();
            list_row.set_child(Some(&row_box));
            list_row.set_activatable(true);

            let path = item.repo_path.clone();
            let view_weak = self.downgrade();
            let click = gtk4::GestureClick::new();
            click.connect_released(move |_, _, _, _| {
                if let Some(view) = view_weak.upgrade() {
                    if let Some(handle) = view.imp().repo_handle.get() {
                        handle.open_repo(path.clone());
                    }
                }
            });
            list_row.add_controller(click);

            imp.repos_list.append(&list_row);
        }
    }
}
